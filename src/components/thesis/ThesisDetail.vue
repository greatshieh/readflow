<template>
  <!-- 论点详情：整套方案的核心界面。
       布局的最重要一条：**反驳分区在最上面**，且完整展开。
       这是刻意反直觉的——所有研究工具都让人方便地收藏"支持我的"，
       结果是论点越收集越自信而不是越准确。把反面证据顶到第一眼，
       是让"我有没有漏掉反证"成为打开论点的第一个动作。 -->
  <!-- v-if 兜底：详情加载失败时 store.detail 会被置空（openThesis 的 catch），
       若无此判断，下面的 `t.xxx` 全会在渲染期炸掉。
       加载中给一行安静的文字，不给整页骨架——论点详情打开通常只需一帧。 -->
  <div v-if="!detail" class="td td-loading">{{ store.error || '加载中…' }}</div>
  <div v-else class="td" ref="rootRef">
    <header class="td-head">
      <div class="td-crumb">
        <button class="link-btn" type="button" @click="emit('back')">← 论点列表</button>
        <span class="spacer"></span>
        <button class="btn btn-danger-text btn-sm" type="button" @click="confirmDelete = true">删除</button>
      </div>

      <div class="td-title-row">
        <span class="td-ent">{{ t.entityName }}</span>
        <span class="st" :class="STATUS_META[t.status].tone">{{ STATUS_META[t.status].label }}</span>
      </div>
      <h1 ref="titleRef" class="td-stmt" tabindex="-1">{{ t.statement }}</h1>

      <div class="td-meta">
        <span class="td-conf">
          置信
          <button
            v-for="i in 5"
            :key="i"
            type="button"
            class="dot"
            :class="{ on: i <= t.confidence }"
            :aria-label="`置信 ${i} 分`"
            :aria-pressed="i === t.confidence"
            @click="setConfidence(i)"
          ></button>
        </span>
        <span class="dot-sep">·</span>
        <span>建于 {{ t.createdAt }}</span>
      </div>

      <!-- 状态操作：状态变更会留痕，所以放在显眼处但不做成大按钮，
           避免误点。已推翻/已验证是可逆的，随时可以改回观察中。 -->
      <div class="td-actions">
        <button
          v-for="s in STATUS_ACTIONS"
          :key="s.value"
          type="button"
          class="btn btn-mini btn-round chip"
          :class="{ 'btn-soft': t.status === s.value }"
          :aria-pressed="t.status === s.value"
          @click="setStatus(s.value)"
        >
          {{ s.label }}
        </button>
        <span class="spacer"></span>
        <button
          class="btn btn-default btn-sm"
          type="button"
          :disabled="challenging"
          :title="'按「口径错 / 已计价 / 反例存在」三类假设这条判断已经错了，倒推最可能错在哪'"
          @click="runChallenge"
        >
          {{ challenging ? '找反证…' : '找反证' }}
        </button>
        <button
          class="btn btn-default btn-sm"
          type="button"
          :disabled="debating"
          :title="'三席交叉质证：一位立论、一位逐条打断、一位裁决。比「找反证」贵（三次调用），但会告诉你这条判断还剩几条腿站着'"
          @click="runDebate"
        >
          {{ debating ? '审查中…' : '审判断' }}
        </button>
        <button class="btn btn-default btn-sm" type="button" @click="startEdit">改判断</button>
      </div>

      <!-- 改判断：单独一个小表单，不挤占详情阅读区 -->
      <div v-if="editing" class="td-edit">
        <textarea v-model="editText" class="td-edit-input" rows="3" maxlength="400"></textarea>
        <textarea
          v-model="editReason"
          class="td-edit-reason"
          rows="2"
          maxlength="120"
          placeholder="为什么改？（可留空，但半年后你会想看到它）"
        ></textarea>
        <div class="td-edit-foot">
          <button class="btn btn-default btn-sm" type="button" @click="editing = false">取消</button>
          <button class="btn btn-primary btn-sm" type="button" :disabled="!editText.trim()" @click="saveEdit">保存</button>
        </div>
      </div>
    </header>

    <!-- 变更理由：点了置信点或状态 chip 后才出现。
         放在头部之下、正文之上：它是个"打断一下"的确认条，
         不该滚进正文里被忽略。 -->
    <div v-if="pendingChange" class="td-pending">
      <span class="td-pending-what">
        {{ pendingChange.kind === 'status' ? '改状态' : `置信改为 ${pendingChange.value} 分` }}
      </span>
      <textarea
        v-model="pendingReason"
        class="td-pending-input"
        rows="2"
        maxlength="120"
        placeholder="为什么？（可留空，但半年后你会想看到它）"
        @keydown.ctrl.enter.prevent="commitPending"
        @keydown.meta.enter.prevent="commitPending"
        @keydown.esc.prevent="cancelPending"
      ></textarea>
      <button class="btn btn-default btn-sm" type="button" @click="cancelPending">取消</button>
      <button class="btn btn-primary btn-sm" type="button" @click="commitPending">确认</button>
    </div>

    <!-- 引导：第一次打开论点时的解释。
         反驳置顶是反直觉设计，不解释会被当成 bug 反馈。 -->
    <p v-if="!guideDismissed && evidence.length > 0" class="td-guide">
      反面证据放在了最上面，这是故意的——收集支持自己的材料很容易，主动看反面才难。
      <button class="link-btn td-guide-x" type="button" aria-label="知道了" @click="dismissGuide">知道了</button>
    </p>

    <div class="td-body">
      <!-- 来源分歧：这一行回答"这条判断是不是只有一家在说"。
           放在证据分区之前——先让用户知道证据的独立性，再看证据本身，
           否则读到 5 条支持证据时会先形成一个"证据很足"的印象，
           再看那句"只有 1 家来源"就已经晚了。 -->
      <DivergenceBadge :thesis-id="t.id" />

      <!-- 对抗审查结果：与证据分区并列，但它说的是"这些证据可能哪里不够"。
           放在证据之前——先给一副"如果错了会怎么错"的眼镜，再看证据。 -->
      <section v-if="challenging || challenge || challengeError" class="td-challenge">
        <div class="td-sec-head">
          <h2 class="td-challenge-title">对抗审查</h2>
          <span v-if="challenge" class="td-sec-n">{{ challenge.hypotheses.length }}</span>
          <span class="spacer"></span>
          <button v-if="challenge" class="link-btn" type="button" @click="challenge = null">
            收起
          </button>
        </div>
        <p v-if="challenging" class="td-challenge-hint">
          正在按「口径错 / 已计价 / 反例存在」三类找反证…
        </p>
        <p v-else-if="challengeError" class="td-challenge-err">{{ challengeError }}</p>
        <template v-else-if="challenge">
          <p class="td-challenge-hint">
            这是"假设这条判断已经错了"的倒推，不是结论。素材不足的那一类会明说缺什么。
            <template v-if="challenge.untraced > 0">
              其中 {{ challenge.untraced }} 条出处没能在素材里核对上，已标「待查」。
            </template>
          </p>
          <ul class="td-challenge-list">
            <li v-for="(h, i) in challenge.hypotheses" :key="i" class="td-challenge-item">
              <div class="td-challenge-item-head">
                <span class="td-challenge-kind">{{ h.kindLabel }}</span>
                <strong>{{ h.title }}</strong>
              </div>
              <p class="td-challenge-detail">{{ h.detail }}</p>
              <p v-if="h.refs.length" class="td-challenge-refs">{{ h.refs.join(' · ') }}</p>
            </li>
          </ul>
        </template>
      </section>

      <!-- 三席审查：与「找反证」同一入口族的二级动作。
           找反证是"三视角并列、发散出假设"，这里是"有对手、收敛成裁决"。
           裁决放前面（用户要的是还剩几条腿），过程默认折叠（质证原文很长，
           但它必须可查——用户会想知道某条腿是被什么打断的）。 -->
      <section v-if="debating || debate || debateError" class="td-challenge td-debate-sec">
        <div class="td-sec-head">
          <h2 class="td-challenge-title">三席审查</h2>
          <span v-if="debate" class="td-sec-n">
            {{ debate.judge.legsLeft }}/{{ debate.judge.legsTotal }}
          </span>
          <span class="spacer"></span>
          <button v-if="debate" class="link-btn" type="button" @click="debate = null">
            收起
          </button>
        </div>
        <p v-if="debating" class="td-challenge-hint">
          正在立论 → 质疑 → 裁决，三次调用，比「找反证」慢一些…
        </p>
        <p v-else-if="debateError" class="td-challenge-err">{{ debateError }}</p>
        <template v-else-if="debate">
          <p class="td-challenge-hint">
            {{ debate.judge.legsTotal }} 条关键假设，还剩
            {{ debate.judge.legsLeft }} 条站着。裁决者没有看过素材，只看了两段论证——
            它判的是"这条腿有没有被打断"，不是"这条判断对不对"。
            <template v-if="debate.challenger.untraced > 0">
              其中 {{ debate.challenger.untraced }} 条质疑的出处没能在素材里核对上。
            </template>
          </p>
          <!-- 同模型必须说清楚：质疑席和立论席是同一个模型时，它的"不同意"更容易
               顺着立论的框架走。静默不提示等于让用户以为跨模型评审在起作用。 -->
          <p v-if="debate.sameModel" class="td-debate-same">
            质疑者与立论者用的是同一个模型（{{ debate.model }}）。同一个模型的偏好一致，
            质疑更容易顺着立论的框架走——在「设置 → AI」里配一个质疑模型可以让它更独立。
          </p>
          <p v-else class="td-debate-cross">
            立论与裁决：{{ debate.model }} · 质疑：{{ debate.challengerModel }}
          </p>
          <p v-if="debatePrev" class="td-debate-prev">
            上次（{{ (debatePrev.createdAt || '').slice(0, 10) }}）：
            {{ debatePrev.legsLeft }}/{{ debatePrev.legsTotal }} 条站着
            <template v-if="debatePrev.legsLeft !== debate.judge.legsLeft">
              → 这次 {{ debate.judge.legsLeft }}/{{ debate.judge.legsTotal }}
            </template>
            <template v-else>→ 这次没有变化</template>
            <!-- 模型换过时对比就不可比了：剩几条腿变了可能只是因为换了模型，
                 不是判断变好或变坏。不标出来用户会读成"我的判断在进步"。 -->
            <span v-if="debatePrev.challengerModel !== debate.challengerModel" class="td-debate-modelchg">
              （质疑模型由 {{ debatePrev.challengerModel || '未记录' }} 换成
              {{ debate.challengerModel }}，这次对比不代表判断变好或变坏）
            </span>
          </p>

          <ul class="td-debate-legs">
            <li
              v-for="a in debate.judge.assumptions"
              :key="a.id"
              class="td-debate-leg"
              :class="'is-' + a.state"
            >
              <span class="td-debate-state">{{ stateLabel(a.state) }}</span>
              <span class="td-debate-id">{{ a.id }}</span>
              <span class="td-debate-why">{{ a.why }}</span>
            </li>
          </ul>

          <p v-if="debate.judge.missingFalsifier" class="td-debate-miss">
            <strong>最该补的判据</strong>：{{ debate.judge.missingFalsifier }}
          </p>

          <div class="td-debate-masters">
            <div v-for="m in debate.judge.masters" :key="m.who" class="td-debate-master">
              <span class="td-debate-who">{{ m.who }}</span>
              <p class="td-debate-view">{{ m.view }}</p>
            </div>
          </div>

          <details class="td-debate-detail">
            <summary>
              看质证过程（立论 {{ debate.proponent.assumptions.length }} 条假设 · 质疑
              {{ debate.challenger.attacks.length }} 条）
            </summary>
            <h3 class="td-debate-sub">立论</h3>
            <p class="td-debate-argument">{{ debate.proponent.text }}</p>
            <h3 class="td-debate-sub">关键假设</h3>
            <ul class="td-debate-args">
              <li v-for="a in debate.proponent.assumptions" :key="a.id">
                <span class="td-debate-id">{{ a.id }}</span>
                {{ a.text }}
                <span v-if="a.ifWrong" class="td-debate-ifwrong">— 若这条错：{{ a.ifWrong }}</span>
              </li>
            </ul>
            <h3 class="td-debate-sub">质疑</h3>
            <ul class="td-challenge-list">
              <li v-for="(at, i) in debate.challenger.attacks" :key="i" class="td-challenge-item">
                <div class="td-challenge-item-head">
                  <span class="td-challenge-kind">
                    对 {{ at.assumption }}｜{{ stateLabel(at.verdict) }}
                  </span>
                </div>
                <p class="td-challenge-detail">{{ at.detail }}</p>
                <p v-if="at.check" class="td-challenge-refs">验证：{{ at.check }}</p>
                <p v-if="at.refs.length" class="td-challenge-refs">{{ at.refs.join(' · ') }}</p>
              </li>
            </ul>
            <template v-if="debate.challenger.uncovered.length">
              <h3 class="td-debate-sub">立论没用到的材料</h3>
              <ul class="td-challenge-list">
                <li
                  v-for="(u, i) in debate.challenger.uncovered"
                  :key="i"
                  class="td-challenge-item"
                >
                  <p class="td-challenge-detail">{{ u.why }}</p>
                  <p v-if="u.refs.length" class="td-challenge-refs">{{ u.refs.join(' · ') }}</p>
                </li>
              </ul>
            </template>
          </details>
        </template>
      </section>

      <!-- ═══ 证据分区：反驳 → 存疑 → 支持 ═══
           `shouldShow` 的取舍：完全还没有证据时，只保留「反驳」这一节的空态
           （它本身就是那句"这不是好消息，而是还没找"，是引导不是占位）；
           存疑/支持的空态一律折叠——否则一条证据都没有时会顶着三段空话，
           让人以为界面坏了。有任意证据后，三节全部展开，空态才重新有意义。 -->
      <section v-for="sec in sections" v-show="shouldShow(sec)" :key="sec.stance" class="td-sec">
        <div class="td-sec-head">
          <h2 :class="sec.tone">{{ sec.title }}</h2>
          <span class="td-sec-n">{{ sec.items.length }}</span>
        </div>

        <p v-if="sec.items.length === 0" class="td-sec-empty">{{ sec.empty }}</p>

        <ul v-else class="td-ev-list">
          <li v-for="ev in sec.items" :key="ev.id" class="td-ev">
            <div class="td-ev-body">
              <!-- 快照是唯一长期可靠的内容：源文章可能已被保留策略清理 -->
              <div class="td-ev-text">{{ ev.snapshotText }}</div>
              <div v-if="ev.note" class="td-ev-note">我的备注：{{ ev.note }}</div>
              <div class="td-ev-foot">
                <span class="td-ev-kind">{{ KIND_LABEL[ev.kind] }}</span>
                <span class="dot-sep">·</span>
                <!-- 性质就地改：重新挂同一条来源会就地更新，不新增行。
                     留「未判定」是合法状态，不催用户选——判断"这句话是谁说的"
                     本身就需要材料。 -->
                <select
                  class="td-ev-claim"
                  :class="{ 'is-set': ev.claimKind !== '' }"
                  :value="ev.claimKind"
                  :aria-label="`证据性质：${CLAIM_KIND_LABEL[ev.claimKind]}`"
                  title="这句话是谁说的：公司自己说的只证明公司这么说过"
                  @change="onClaimChange(ev, $event)"
                >
                  <option v-for="o in CLAIM_KIND_OPTIONS" :key="o.value" :value="o.value">
                    {{ o.label }}
                  </option>
                </select>
                <template v-if="ev.articleId !== null">
                  <span class="dot-sep">·</span>
                  <button class="td-ev-open" type="button" @click="openArticle(ev.articleId)">
                    {{ ev.articleTitle || '打开原文' }}
                  </button>
                </template>
                <template v-else>
                  <span class="dot-sep">·</span>
                  <span class="td-ev-gone">原文已清理（证据靠快照保留）</span>
                </template>
                <span class="spacer"></span>
                <button class="btn btn-icon btn-mini btn-quiet btn-quiet-danger td-ev-x" type="button" aria-label="摘掉这条证据" title="摘掉" @click="removeEvidence(ev.id)">
                  ✕
                </button>
              </div>
            </div>
          </li>
        </ul>
      </section>

      <!-- ═══ 变更记录：回答"我当初为什么这么判断" ═══ -->
      <section class="td-sec">
        <div class="td-sec-head">
          <h2>判断变更</h2>
          <span class="td-sec-n">{{ revisions.length }}</span>
        </div>
        <p v-if="revisions.length === 0" class="td-sec-empty">还没有变更过。</p>
        <ul v-else class="td-rev-list">
          <li v-for="r in revisions" :key="r.id" class="td-rev">
            <span class="td-rev-when">{{ r.createdAt }}</span>
            <span class="td-rev-what">{{ describeRevision(r) }}</span>
            <span v-if="r.reason" class="td-rev-reason">理由：{{ r.reason }}</span>
          </li>
        </ul>
      </section>

      <!-- ═══ 时间线供血（P5）：该实体最近事件，一键挂载 ═══ -->
      <section class="td-sec" v-if="visibleTimeline.length > 0">
        <div class="td-sec-head">
          <h2>该实体最近事件</h2>
          <span class="td-sec-n">{{ visibleTimeline.length }}</span>
        </div>
        <p class="td-sec-tip">还没挂到论点的，可以直接选立场挂上去。</p>
        <ul class="td-tl-list">
          <li v-for="ev in visibleTimeline" :key="ev.id" class="td-tl">
            <div class="td-tl-main">
              <span class="td-tl-date">{{ ev.eventDate || '—' }}</span>
              <span class="td-tl-type">{{ ev.eventType }}</span>
              <span class="td-tl-fact">{{ ev.fact }}</span>
            </div>
            <div class="td-tl-acts">
              <button class="btn btn-mini mini" type="button" title="作为支持证据" @click="attachTimeline(ev.id, 'support')">支持</button>
              <button class="btn btn-mini mini bad" type="button" title="作为反驳证据" @click="attachTimeline(ev.id, 'oppose')">反驳</button>
              <button class="btn btn-mini mini" type="button" title="作为存疑证据" @click="attachTimeline(ev.id, 'mixed')">存疑</button>
            </div>
          </li>
        </ul>
      </section>
    </div>

    <!-- 删除确认：删除连带证据一起没，必须明确说。
         只有证据与变更记录在详情数据里（`thesis_detail` 就返回这两样），能报出条数；
         判据、复盘条目、审查记录、由它升级上来的备忘都不在详情里，只说清"会被一起删"，
         不编条数——编出来的数字用户没法核对，反而更不可信。 -->
    <BaseModal :open="confirmDelete" title="删除论点" size="sm" @close="confirmDelete = false">
      <p class="cf-text">
        将删除「{{ t.statement }}」以及它的 {{ evidence.length }} 条证据和
        {{ revisions.length }} 条变更记录，连同判据、复盘条目、审查记录与由它升级上来的备忘。
        这个动作不能撤销。
      </p>
      <div class="cf-foot">
        <button class="btn btn-default btn-sm" type="button" @click="confirmDelete = false">取消</button>
        <button class="btn-danger" type="button" @click="doDelete">删除</button>
      </div>
    </BaseModal>
  </div>
</template>

<script setup lang="ts">
/**
 * 论点详情
 *
 * # 职责
 * 展示一个论点的全貌：判断本体、证据四分区、变更记录、实体最近事件（供血）。
 *
 * # 三个刻意的设计
 * 1. 反驳置顶：对抗确认偏误（见模板顶部注释）。首次打开时给一次引导。
 * 2. 证据用快照渲染，不用实时内容：文章有保留策略、事件是级联删除，
 *    实时内容会随着时间蒸发。快照是"三个月后还能读"的唯一保证。
 * 3. 状态与置信度改动都留痕：半年后回看，最重要的是"我什么时候改的主意、为什么"。
 */
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseModal from '@/components/BaseModal.vue'
import DivergenceBadge from './DivergenceBadge.vue'
import type { ThesisLabelInput } from '@/utils/originLabel'
import {
  useThesesStore,
  KIND_LABEL,
  STATUS_META,
  CLAIM_KIND_LABEL,
  CLAIM_KIND_OPTIONS,
  type Evidence,
  type EvidenceClaimKind,
  type EvidenceStance,
  type Revision,
  type ThesisStatus,
} from '@/stores/theses'

const props = defineProps<{
  thesisId: number
  /**
   * 打开后直接进入「改判断」态
   *
   * 列表右键「改判断」用：用户在那里已经表达了编辑意图，再让他在详情里找一次按钮
   * 是多余的。消费一次后由 `edit-consumed` 通知外壳复位，否则下一次打开别的论点
   * 会跟着自动进编辑态。
   */
  autoEdit?: boolean
}>()

const emit = defineEmits<{
  (e: 'back'): void
  /**
   * 请求打开原文（交给外壳跳主屏阅读区）
   *
   * 第二个参数是"跳转现场"：滚动量只有本组件知道（滚动容器 `.td` 在这里），
   * 论点快照也必须在关闭详情之前取——`ThesisPanel` 收到本事件后会立刻
   * `closeThesis()`，届时 `store.detail` 已经空了，外壳再也拼不出栏上那句文案。
   */
  (e: 'open-article', articleId: number, meta: { scrollTop: number; thesis: ThesisLabelInput }): void
  (e: 'deleted'): void
  /** `autoEdit` 已消费：外壳据此复位，避免下一条论点跟着自动进编辑态 */
  (e: 'edit-consumed'): void
}>()

const store = useThesesStore()

/** 详情（null 时组件不该被渲染，但类型上要守一下） */
const detail = computed(() => store.detail)
const t = computed(() => detail.value!.thesis)
const evidence = computed(() => detail.value?.evidence ?? [])
const revisions = computed(() => detail.value?.revisions ?? [])

const titleRef = ref<HTMLElement | null>(null)
/**
 * 详情根元素（`.td`）：本页签的滚动容器
 *
 * 跳原文前读它的 `scrollTop`（返回时由外壳写回），以及供 `ThesisPanel` 取到它做恢复。
 */
const rootRef = ref<HTMLElement | null>(null)
const editing = ref(false)
const editText = ref('')
/** 「改判断」时的理由（可空） */
const editReason = ref('')
/**
 * 待确认的置信/状态变更及其理由
 *
 * 为什么不是"直接改完再说"：置信度和状态的变化是论点台账最有价值的历史，
 * 事后补理由没人会补。改完立刻给一个输入框（可跳过），是唯一能让人真写下来的时机。
 */
const pendingChange = ref<{ kind: 'confidence' | 'status'; value: number | ThesisStatus } | null>(null)
const pendingReason = ref('')
const confirmDelete = ref(false)
/** 引导条是否已关（本次会话内关掉就不再出现，不做持久化：
 *  它只需要说一次"这是故意的"，不需要长期占位） */
const guideDismissed = ref(false)

interface ChallengeHypothesis {
  kind: string
  kindLabel: string
  title: string
  detail: string
  refs: string[]
  traced: boolean
}

interface ChallengeReport {
  thesisId: number
  model: string
  hypotheses: ChallengeHypothesis[]
  untraced: number
  raw: string
}

/** 一条关键假设（立论者自己声明的"这条错了结论就塌"） */
interface KeyAssumption {
  id: string
  text: string
  ifWrong: string
}

interface DebateAttack {
  assumption: string
  /** broken / stands / insufficient（质疑者的初步判断，不是终审） */
  verdict: string
  detail: string
  refs: string[]
  check: string
  traced: boolean
}

interface DebateReport {
  thesisId: number
  model: string
  /** 质疑席实际用的模型名（未配置第二模型时与 model 相同） */
  challengerModel: string
  /** 质疑席与立论席是否同模型——true 时界面必须提示，不能静默 */
  sameModel: boolean
  proponent: { text: string; assumptions: KeyAssumption[] }
  challenger: {
    attacks: DebateAttack[]
    uncovered: { refs: string[]; why: string }[]
    untraced: number
  }
  judge: {
    assumptions: { id: string; state: string; why: string }[]
    legsLeft: number
    legsTotal: number
    missingFalsifier: string
    masters: { who: string; view: string }[]
  }
  rawProponent: string
  rawChallenger: string
  rawJudge: string
}

/** 历史审查（只用于"上次几条腿"的对比） */
interface DebateHistoryItem {
  id: number
  model: string
  /** 质疑席模型名；空串表示这条记录早于跨模型改造 */
  challengerModel: string
  legsLeft: number
  legsTotal: number
  verdict: string
  createdAt: string
}

const challenging = ref(false)
/** 审查结果（null = 没跑过或已收起） */
const challenge = ref<ChallengeReport | null>(null)
/** 审查失败原因 */
const challengeError = ref('')

const debating = ref(false)
/** 三席审查结果（null = 没跑过或已收起） */
const debate = ref<DebateReport | null>(null)
/** 三席审查失败原因 */
const debateError = ref('')
/** 上一次审查：用于"上次剩几条腿、这次剩几条"的对比（只在已有历史时有值） */
const debatePrev = ref<DebateHistoryItem | null>(null)

/**
 * 跑一次对抗审查
 *
 * 与 Agent 里的 `challenge_thesis` 工具是两条路：那个只取素材、由会话里的模型
 * 组织结论；这里自己调一次模型，产出结构化的三类假设。都不写业务表——
 * 反证假设是推理中间物，不是用户资产，写进台账会污染它。
 */
async function runChallenge(): Promise<void> {
  challenging.value = true
  challengeError.value = ''
  challenge.value = null
  try {
    challenge.value = await invoke<ChallengeReport>('thesis_challenge', {
      thesisId: t.value.id,
      // 与摘要 / 翻译同一条链路：设置页只有一个提供商，标识固定为 agnes
      providerId: 'agnes',
    })
  } catch (e) {
    challengeError.value = e instanceof Error ? e.message : String(e)
  } finally {
    challenging.value = false
  }
}

/** 假设状态的显示词（三态：站住 / 被打断 / 判不了） */
function stateLabel(state: string): string {
  if (state === 'stands') return '站住'
  if (state === 'broken') return '被打断'
  return '材料不足'
}

/**
 * 跑一次三席审查
 *
 * 与「找反证」不是"更高级/更基础"的关系，而是回答两个不同问题：那边是
 * "可能错在哪"（发散，一次调用），这里是"这条论证还剩几条腿站着"
 * （收敛，三次串行：立论 → 质疑 → 裁决）。
 *
 * 跑完顺手取一次历史：只有两次都有记录时才显示对比——单次结果本身说明不了
 * 判断是在变好还是在无声退化，有对比才有意义。取历史失败不算整次失败。
 */
async function runDebate(): Promise<void> {
  debating.value = true
  debateError.value = ''
  debate.value = null
  debatePrev.value = null
  try {
    debate.value = await invoke<DebateReport>('thesis_debate', {
      thesisId: t.value.id,
      // 与摘要 / 翻译同一条链路：设置页只有一个提供商，标识固定为 agnes
      providerId: 'agnes',
    })
    try {
      const items = await invoke<DebateHistoryItem[]>('thesis_debate_history', {
        thesisId: t.value.id,
        limit: 2,
      })
      // items[0] 是刚存进去的这次，items[1] 才是上一次
      debatePrev.value = items.length >= 2 ? (items[1] ?? null) : null
    } catch {
      debatePrev.value = null
    }
  } catch (e) {
    debateError.value = e instanceof Error ? e.message : String(e)
  } finally {
    debating.value = false
  }
}

/**
 * 跳原文：把"跳转现场"一起交出去
 *
 * 两样东西只有本组件能给出：
 * 1. 滚动量——滚动容器 `.td` 在这里，外壳量不到；
 * 2. 论点快照——`ThesisPanel` 收到事件后会立刻 `closeThesis()` 把 `store.detail`
 *    置空，晚一步外壳就只能拼出一条没有实体名、没有陈述的栏。
 */
function openArticle(articleId: number) {
  emit('open-article', articleId, {
    scrollTop: rootRef.value?.scrollTop ?? 0,
    thesis: { id: t.value.id, entityName: t.value.entityName, statement: t.value.statement },
  })
}

// 供 `ThesisPanel` 在其恢复流程里取到滚动容器：把元素暴露出去而不是把"怎么滚"写在这里，
// 是因为恢复的时机（数据到位之后）只有容器那一层知道
defineExpose({ getScrollEl: () => rootRef.value })

const STATUS_ACTIONS: Array<{ value: ThesisStatus; label: string }> = [
  { value: 'active', label: '观察中' },
  { value: 'confirmed', label: '已验证' },
  { value: 'refuted', label: '已推翻' },
  { value: 'archived', label: '归档' },
]

/** 该实体最近事件（供血） */
interface TimelineEvent {
  id: number
  eventType: string
  fact: string
  eventDate: string
}
/** 供血时间线只看最近 60 天：太老的事件更可能已经把结论"打进去了"，
 *  再挂它只是凑数，反而稀释证据质量 */
const TIMELINE_DAYS = 60
/** 一次最多取 20 条：供血区是"顺手补充"的通道，不能长到压过证据区 */
const TIMELINE_LIMIT = 20
const timeline = ref<TimelineEvent[]>([])

/** 时间线里已经挂到本论点的来源 refId 集合，用来隐藏已挂条目（避免重复操作） */
const attachedRefIds = computed(() => new Set(evidence.value.filter((e) => e.kind === 'event').map((e) => e.refId)))

const visibleTimeline = computed(() => timeline.value.filter((e) => !attachedRefIds.value.has(e.id)))

/** 三档证据分区（顺序 = 显示顺序 = 认知优先级） */
const sections = computed(() => {
  const mk = (stance: EvidenceStance, title: string, tone: string, empty: string) => ({
    stance,
    title,
    tone,
    empty,
    items: evidence.value.filter((e) => e.stance === stance),
  })
  return [
    mk('oppose', '反驳', 'bad', '还没有反面证据。这不是好消息，而是还没找——试一段时间线里的事件，或者主动搜一次反方观点。'),
    mk('mixed', '存疑', 'mixed', '没有存疑的证据。'),
    mk('support', '支持', 'ok', '还没有支持证据。'),
  ]
})

/**
 * 某证据分区是否要渲染
 *
 * 规则见模板注释：空证据时只留「反驳」那一节的引导文案。
 */
function shouldShow(sec: { stance: EvidenceStance; items: unknown[] }): boolean {
  if (sec.items.length > 0) return true
  if (evidence.value.length > 0) return true
  return sec.stance === 'oppose'
}

function describeRevision(r: Revision): string {
  if (r.field === 'confidence') return `置信度 ${r.fromValue} → ${r.toValue}`
  if (r.field === 'status') {
    const f = STATUS_META[r.fromValue as ThesisStatus]?.label ?? r.fromValue
    const to = STATUS_META[r.toValue as ThesisStatus]?.label ?? r.toValue
    return r.fromValue === '' ? `建立为「${to}」` : `状态 ${f} → ${to}`
  }
  return '判断文本已修改'
}

function dismissGuide() {
  guideDismissed.value = true
}

function startEdit() {
  editText.value = t.value.statement
  editReason.value = ''
  editing.value = true
}

async function saveEdit() {
  const text = editText.value.trim()
  if (!text) return
  const reason = editReason.value.trim() || '修改判断'
  await store.update(props.thesisId, { statement: text, reason })
  editing.value = false
  editReason.value = ''
}

function setStatus(s: ThesisStatus) {
  if (s === t.value.status) return
  // 不立刻写库：先问一句"为什么"，见 pendingChange 的注释
  pendingChange.value = { kind: 'status', value: s }
  pendingReason.value = ''
}

function setConfidence(v: number) {
  if (v === t.value.confidence) return
  pendingChange.value = { kind: 'confidence', value: v }
  pendingReason.value = ''
}

/** 放弃这次变更（不写库） */
function cancelPending() {
  pendingChange.value = null
  pendingReason.value = ''
}

/**
 * 提交待确认的变更（理由可空）
 *
 * 理由留空也放行：强制填写只会让人随便敲两个字，反而污染变更记录。
 */
async function commitPending() {
  const p = pendingChange.value
  if (!p) return
  const reason = pendingReason.value.trim()
  pendingChange.value = null
  if (p.kind === 'status') {
    await store.update(props.thesisId, { status: p.value as ThesisStatus, reason })
  } else {
    await store.update(props.thesisId, { confidence: p.value as number, reason })
  }
  pendingReason.value = ''
}

async function removeEvidence(id: number) {
  await store.removeEvidence(id)
}

/**
 * 改一条已挂证据的性质
 *
 * 走独立的轻量入口而不是「重新挂同一条来源」：源可能已被保留策略清理，
 * 那时重新挂载会报错，而改一个标记不该依赖源还在。
 */
async function onClaimChange(ev: Evidence, e: Event) {
  const claimKind = (e.target as HTMLSelectElement).value as EvidenceClaimKind
  if (claimKind === ev.claimKind) return
  await store.setClaimKind(ev.id, claimKind)
}

async function attachTimeline(refId: number, stance: EvidenceStance) {
  await store.addEvidence({
    thesisId: props.thesisId,
    kind: 'event',
    refId,
    stance,
    // 不传性质：这次没提就不写，挂在下面的证据行里再标也一样
  })
}

async function doDelete() {
  await store.remove(props.thesisId)
  confirmDelete.value = false
  emit('deleted')
}

/**
 * 拉该实体的事件时间线
 *
 * 用现有 `research_events_timeline` 命令（按实体筛选），不新增后端接口。
 */
async function loadTimeline() {
  try {
    // 后端签名是 (days, entity_id, event_type, sentiment, keyword)，五个参数都要传全：
    // days 必填，其余传 null 表示不筛。命令返回 EventWithContext（无 serde rename），
    // 字段是 snake_case，这里逐字段收敛成前端 camelCase。
    const rows = await invoke<Array<Record<string, unknown>>>('research_events_timeline', {
      days: TIMELINE_DAYS,
      entityId: t.value.entityId,
      eventType: null,
      sentiment: null,
      keyword: null,
    })
    timeline.value = rows
      .map((r) => ({
        id: Number(r.id),
        eventType: String(r.event_type ?? ''),
        fact: String(r.fact ?? ''),
        // 与事件时间线同一口径：原文没写事件日就显示报道日（后端在 display_date 里算好）
        eventDate: String(r.display_date ?? r.event_date ?? ''),
      }))
      // 后端按时间倒序返回；这里只保留最近 N 条，够"供血"且不让列表压过证据区
      .slice(0, TIMELINE_LIMIT)
  } catch {
    // 时间线只是"供血"，取不到不影响论点本身可读 → 静默降级
    timeline.value = []
  }
}

async function bootstrap() {
  await store.openThesis(props.thesisId)
  await loadTimeline()
  await nextTick()
  titleRef.value?.focus()
  // 列表右键「改判断」：数据到位后直接进编辑态，并立刻通知外壳复位。
  // 放在 bootstrap 末尾而不是 watch 里：编辑表单要预填 `t.statement`，
  // 详情没加载完时预填的是空串。
  if (props.autoEdit && detail.value) {
    startEdit()
    emit('edit-consumed')
  }
}

watch(() => props.thesisId, () => void bootstrap(), { immediate: true })
onMounted(() => {
  void bootstrap()
})
</script>

<style scoped>
/* 变更理由条：一行动作，不换行，宽度收敛在正文行宽内 */
.td-pending {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  margin: 0 var(--sp-5) var(--sp-15);
  padding: var(--sp-15) var(--sp-3);
  background: var(--primary-tint);
  border-radius: var(--r-md);
  flex-wrap: wrap;
}
.td-pending-what {
  flex-shrink: 0;
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--primary);
}
.td-pending-input {
  flex: 1 1 200px;
  min-width: 0;
  font-family: inherit;
  font-size: var(--fs-sm);
  padding: var(--sp-1) var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
  color: var(--text-primary);
  line-height: 1.5;
  resize: vertical;
}
.td-pending-input:focus {
  outline: none;
  border-color: var(--primary);
}

.td-loading {
  padding: var(--sp-6) var(--sp-5);
  font-size: var(--fs-md);
  color: var(--text-tertiary);
}
.td {
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex: 1;
  gap: var(--sp-2);
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: var(--sp-4) var(--sp-5) var(--sp-6);
}
.td-head {
  flex-shrink: 0;
}
.td-crumb {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  margin-bottom: var(--sp-15);
}
.spacer {
  flex: 1 1 auto;
  min-width: 0;
}
.title-row,
.td-title-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  margin-bottom: 4px;
}
.td-ent {
  font-size: var(--fs-modal-label);
  font-weight: 500;
  color: var(--primary);
}
.st {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: var(--fs-modal-meta);
  font-weight: 500;
}
.st.active {
  background: var(--primary-soft);
  color: var(--primary-text);
}
.st.ok {
  background: color-mix(in srgb, var(--success) 14%, transparent);
  color: var(--success-text);
}
.st.bad {
  background: color-mix(in srgb, var(--danger) 12%, transparent);
  color: var(--danger-text);
}
.st.muted {
  background: var(--fill);
  color: var(--text-tertiary);
}
.td-stmt {
  margin: 0 0 var(--sp-2);
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
  outline: none;
  max-width: 34em;
}
.td-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  margin-bottom: var(--sp-3);
}
.td-conf {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}
.dot {
  width: 8px;
  height: 8px;
  padding: 0;
  border-radius: 50%;
  border: 1px solid var(--border);
  background: var(--surface);
  cursor: pointer;
}
.dot.on {
  background: var(--primary);
  border-color: var(--primary);
}
.dot:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 2px;
}
.dot-sep {
  opacity: 0.6;
}
.td-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-05);
  flex-wrap: wrap;
  margin-bottom: var(--sp-2);
}
/* 状态 chip：外观来自 `.btn .btn-mini .btn-round`，选中态用 `.btn-soft`。
   此前这里与 `ThesisList.vue` 各有一份**逐字相同**的 `.chip` 定义（26px 药丸），
   而列表那份还漏了 `:focus-visible`——同一颗 chip 在两个页面焦点表现不同。 */
.td-edit {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  margin-bottom: var(--sp-2);
}
.td-edit-input {
  width: 100%;
  padding: var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
  color: var(--text-primary);
  font-family: inherit;
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  resize: vertical;
}
.td-edit-input:focus {
  outline: none;
  border-color: var(--primary);
}
.td-edit-reason {
  width: 100%;
  font-family: inherit;
  font-size: var(--fs-sm);
  padding: var(--sp-1) var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
  color: var(--text-primary);
  margin-top: var(--sp-05);
  line-height: 1.5;
  resize: vertical;
}
.td-edit-reason:focus {
  outline: none;
  border-color: var(--primary);
}
.td-edit-foot {
  display: flex;
  justify-content: flex-end;
  gap: var(--sp-2);
}
.td-guide {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-2);
  margin: 0 0 var(--sp-2);
  padding: var(--sp-2) var(--sp-3);
  border-radius: var(--r-md);
  border: 1px solid color-mix(in srgb, var(--primary) 28%, var(--border));
  background: var(--primary-soft);
  font-size: var(--fs-modal-meta);
  line-height: 1.6;
  color: var(--text-secondary);
}
/* 「知道了」用全局 `.link-btn`，这里只留把它推到行尾的布局。 */
.td-guide-x {
  flex-shrink: 0;
  margin-left: auto;
}
.td-body {
  display: flex;
  flex-direction: column;
  gap: var(--sp-4);
  max-width: 38em;
}
.td-sec {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}
.td-sec-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding-bottom: 2px;
  border-bottom: 1px solid var(--border);
}
.td-sec-head h2 {
  margin: 0;
  font-size: var(--fs-modal-label);
  font-weight: 600;
}
.td-sec-head h2.bad {
  color: var(--danger-text);
}
.td-sec-head h2.mixed {
  color: var(--warning-text);
}
.td-sec-head h2.ok {
  color: var(--success-text);
}
.td-sec-head h2 {
  color: var(--text-primary);
}
.td-sec-n {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
.td-sec-empty {
  margin: 0;
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}
.td-sec-tip {
  margin: 0;
  font-size: var(--fs-modal-label);
  color: var(--text-tertiary);
}
.td-ev-list,
.td-rev-list,
.td-tl-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}
.td-ev {
  padding: 9px 11px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
}
.td-ev-text {
  font-size: var(--fs-modal-body);
  line-height: 1.55;
  color: var(--text-primary);
  white-space: pre-wrap;
  word-break: break-word;
}
.td-ev-note {
  margin-top: 4px;
  font-size: var(--fs-modal-label);
  color: var(--text-secondary);
  font-style: italic;
}
.td-ev-foot {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 6px;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  min-width: 0;
}
.td-ev-kind {
  flex-shrink: 0;
}
/* 性质选择器：默认「未判定」用三级灰，标了才用正文色——
   没标是常态，不该在每条证据底下都亮一个控件。 */
.td-ev-claim {
  flex-shrink: 0;
  border: none;
  background: none;
  padding: 0;
  font-family: inherit;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  cursor: pointer;
  max-width: 9em;
}
.td-ev-claim.is-set {
  color: var(--text-secondary);
}
.td-ev-claim:hover,
.td-ev-claim:focus-visible {
  color: var(--text-primary);
}
.td-ev-open {
  border: none;
  background: none;
  padding: 0;
  color: var(--primary);
  font-family: inherit;
  font-size: var(--fs-modal-meta);
  cursor: pointer;
  max-width: 22em;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.td-ev-open:hover {
  text-decoration: underline;
}
.td-ev-gone {
  font-style: italic;
}
/* 摘证据钮：外观来自 `.btn .btn-icon .btn-mini .btn-quiet .btn-quiet-danger`
   （24×24 幽灵图标钮，悬停透危险色）。这里只留"悬停证据行才显形"这个交互，
   以及 `font-size`——它是 ✕ 字形而不是 svg，要单独给字号。 */
.td-ev-x {
  font-size: var(--fs-xs);
  line-height: 1;
  opacity: 0;
  transition: opacity var(--m-tap) var(--m-ease-out);
}
.td-ev:hover .td-ev-x,
.td-ev-x:focus-visible {
  opacity: 1;
}
.td-rev {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  font-size: var(--fs-modal-meta);
  flex-wrap: wrap;
}
.td-rev-when {
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
  flex-shrink: 0;
}
.td-rev-what {
  color: var(--text-secondary);
}
.td-rev-reason {
  color: var(--text-tertiary);
  font-style: italic;
  /* 变更理由是多行输入，换行要显示出来 */
  white-space: pre-wrap;
}
.td-tl {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-2);
  padding: 7px 9px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
}
.td-tl-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: baseline;
  gap: 5px;
  flex-wrap: wrap;
}
.td-tl-date {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
.td-tl-type {
  flex-shrink: 0;
  padding: 0 5px;
  border-radius: 4px;
  background: var(--fill);
  font-size: var(--fs-modal-meta);
  color: var(--text-secondary);
}
.td-tl-fact {
  font-size: var(--fs-modal-label);
  line-height: 1.5;
  color: var(--text-primary);
  word-break: break-word;
}
.td-tl-acts {
  flex-shrink: 0;
  display: flex;
  gap: 2px;
}
/* 时间线上的「支持 / 反驳 / 存疑」是 `.btn .btn-mini`（24px）——此前是 22px 的
   自建方块，比别处所有行内小钮都矮 2px。这里只留「反驳」本行的危险色反馈：
   其余配色由 `.btn` 提供，红色只在悬停时透出（常显红会让整列变吵）。 */
.mini.bad:hover:not(:disabled) {
  border-color: var(--danger);
  background: var(--danger-fg);
  color: var(--danger-text);
}
/* 按钮一律走全局 `.btn` 族（基类 + 修饰类 + 尺寸档），本文件不再自建。
   这里曾有一份私有的 `.btn-ghost / .btn-primary / .btn-danger`：
   只有这个组件在用，且绕开了 `.btn` 基类，于是高度、内边距、圆角、字号全靠
   这几条临时声明，与弹窗底部那排按钮对不上。删掉，别再长回来。 */
.cf-text {
  margin: 0 0 var(--sp-3);
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.cf-foot {
  display: flex;
  justify-content: flex-end;
  gap: var(--sp-2);
}

/* ─── 对抗审查
   与证据分区同样的骨架（.td-sec-head），但底色区分开：它是一段"推理产物"，
   不是台账里的记录，下次打开就没了。用虚线边提醒这一点。 */
.td-challenge {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3);
  border: 1px dashed var(--border);
  border-radius: var(--r-md);
  background: var(--surface-muted);
}
.td-challenge-title {
  margin: 0;
  font-size: var(--fs-modal-label);
  font-weight: 600;
  color: var(--text-primary);
}
.td-challenge-hint {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.td-challenge-err {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--danger-text);
}
.td-challenge-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
}
.td-challenge-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding-left: var(--sp-2);
  border-left: 2px solid var(--border);
}
.td-challenge-item-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  font-size: var(--fs-modal-label);
  color: var(--text-primary);
}
.td-challenge-kind {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-secondary);
  background: var(--fill);
  border-radius: var(--r-sm);
  padding: 1px 5px;
}
.td-challenge-detail {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}
.td-challenge-refs {
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}

/* ─── 三席审查：裁决在前，过程折叠
   外壳沿用 .td-challenge（虚线框 + 浅底），这里只补三席特有的几块：
   腿的状态行、判据提示、四个视角的短评、可折叠的质证原文。 */
.td-debate-prev {
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

/* 同模型提示：这是"功能没完全生效"的告知，不是错误，所以用提示色不用错误色 */
.td-debate-same {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
  padding: 6px 8px;
  border-left: 2px solid var(--panel-border);
  background: var(--surface-muted);
}

/* 跨模型时的一行模型署名：确认配置生效了 */
.td-debate-cross {
  margin: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

.td-debate-modelchg {
  display: block;
  margin-top: 2px;
  color: var(--text-secondary);
}

.td-debate-legs {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.td-debate-leg {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
}

.td-debate-state {
  flex: none;
  padding: 1px 6px;
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

/* 站住用绿、被打断用红：与「校准面板」的涨跌配色区分开——
   这里表达的是论证状态，不是盈亏方向 */
.td-debate-leg.is-stands .td-debate-state {
  color: var(--success-text);
  border-color: currentColor;
}

.td-debate-leg.is-broken .td-debate-state {
  color: var(--danger-text);
  border-color: currentColor;
}

.td-debate-id {
  flex: none;
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}

.td-debate-why {
  color: var(--text-secondary);
}

.td-debate-miss {
  margin: 0;
  padding-left: var(--sp-2);
  border-left: 2px solid var(--warning);
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}

.td-debate-masters {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: var(--sp-2);
}

.td-debate-master {
  padding: var(--sp-2);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
}

.td-debate-who {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

.td-debate-view {
  margin: 4px 0 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}

.td-debate-detail summary {
  cursor: pointer;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

.td-debate-sub {
  margin: var(--sp-3) 0 var(--sp-1);
  font-size: var(--fs-modal-label);
  font-weight: 600;
  color: var(--text-primary);
}

.td-debate-argument {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
  white-space: pre-wrap;
}

.td-debate-args {
  margin: 0;
  padding-left: 1.2em;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-body);
  color: var(--text-secondary);
}

.td-debate-ifwrong {
  color: var(--text-tertiary);
}
</style>
