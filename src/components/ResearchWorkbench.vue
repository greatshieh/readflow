<template>
  <!-- 研究工作台内核：五个页签（时间线 / 报告 / 实体 / 覆盖 / 论点）的容器与切换。
       这是工作台唯一的完整实现——页签内容、跨页签协调、返回来源恢复只写一遍；
       宿主只有一个：`ResearchView`（主屏全屏视图，NavRail「研究」入口）。

       根元素 .workbench 占满宿主给的区域（`.app-body` 去掉订阅栏后的剩余空间）。
       退出走 NavRail 切走或全局 Esc：这是长会话工作台，误关要重新点入口才回得来
       （无快捷键），所以不提供"点面板外一点就关"这类位置信号出口。
       关系图不在此处——它只在主屏全宽展示（入口见 NavRail 与 D 键）。 -->
  <div class="workbench" :style="{ '--wb-nav-w': navWidth + 'px' }">
    <!-- 左列：标题 + 纵排页签 -->
    <aside class="side-nav">
      <div class="side-head">
        <h3>研究工作台</h3>
      </div>
      <nav class="side-tabs">
        <p class="side-group">台账</p>
        <button class="side-tab" :class="{ active: tab === 'timeline' }" @click="tab = 'timeline'">
          事件时间线
        </button>
        <button class="side-tab" :class="{ active: tab === 'reports' }" @click="tab = 'reports'">
          报告
        </button>
        <button class="side-tab" :class="{ active: tab === 'entities' }" @click="tab = 'entities'">
          实体管理
        </button>
        <!-- 「主题」紧跟实体管理：两者都是"系统按什么组织材料"这一层，但颗粒不同——
             实体是**谁**（宁德时代），主题是**什么问题**（固态电池、关税落地）。
             一个主题横跨 N 个实体，混进实体树里既排不出父子关系、也没法按主题筛事件。 -->
        <button class="side-tab" :class="{ active: tab === 'topics' }" @click="tab = 'topics'">
          主题
        </button>
        <!-- 「覆盖」与「实体管理」平级（这次改版的结论，别再拆回去）。
             曾被做成实体页签内的第二个视图 + 侧栏子项，理由是"两者共用同一批实体数据"。
             那个理由在数据层成立、在界面层不成立：覆盖只能从已有实体里选，只说明它
             需要一个"去加标的"的空态出口，不说明它该和实体管理挤在一个页签里。
             两个任务是不同的心智——实体管理是**配置**（系统盯谁，低频一次），
             覆盖是**台账/决策记录**（为什么盯、何时退出，反复回看）。
             把记录藏在设置的第二个视图里，等于每次回看都要先进设置；
             而且论点已是独立页签，覆盖与它同族（都是"我写下的判断"），
             旧的从属结构把同族的东西拆在了两个层级。
             ⚠ 「覆盖」的 active 只看 tab，不再有 entityView 这个二级状态。 -->
        <button class="side-tab" :class="{ active: tab === 'coverage' }" @click="tab = 'coverage'">
          覆盖
        </button>
        <!-- 论点放在最后而不是最前：时间线是全应用的入口（每天开机先看它），
             论点是自己写下的判断，频率低但深度高。它紧邻「覆盖」是拆分后的意外收益——
             两者同族（都是"我写下的判断"：覆盖记标的的持有逻辑，论点记判断本身），
             现在它们终于相邻了，而旧结构里覆盖藏在实体管理下面就做不到 -->
        <button class="side-tab" :class="{ active: tab === 'theses' }" @click="tab = 'theses'">
          论点
          <span v-if="thesesStore.stats.challenged > 0" class="side-dot" aria-hidden="true"></span>
        </button>
        <!-- 「待审」放在论点之后：它是抽取链路的把关口，不是台账。
             角标是数字而不是小红点——用户要能一眼看出"攒了多少条没看"，
             小红点只说"有"，攒到 40 条和有 1 条的紧迫程度完全不同。 -->
        <button class="side-tab" :class="{ active: tab === 'staging' }" @click="tab = 'staging'">
          待审
          <span v-if="stagingStore.pendingCount > 0" class="side-count">
            {{ stagingStore.pendingCount }}
          </span>
        </button>

        <!-- 「工作流」不是页签组：复盘是独立主屏视图（有会话状态，PRD-05 §1），
             组装是只读预览弹窗（§0）。列在这里是因为用户会到工作台里找它们；
             它们不高亮、不带 active 态——这正是"它们不装在这个容器里"的诚实表达。
             与其让用户翻遍页签找不到，不如摆出来并在点击时送到正确的地方。 -->
        <p class="side-group">工作流</p>
        <button class="side-tab action" type="button" @click="onGotoReview">
          复盘
          <span class="side-jump" aria-hidden="true">↗</span>
        </button>
        <button class="side-tab action" type="button" @click="openCompose()">组装</button>
      </nav>
    </aside>

    <!-- 左列 ↔ 内容区的可拖拽分隔条：宽度记忆见脚本区 NAV_W_* 一节 -->
    <div
      class="side-resizer"
      title="拖拽调整导航列宽度"
      @mousedown="startNavResize"
    ></div>

    <!-- 右列：固定标题栏 + 滚动内容区 -->
    <div class="side-main">
      <!-- 固定标题栏：只显示当前页签名称，不随内容滚动。
           工作台没有关闭钮：退出靠 NavRail 切走或全局 Esc（长会话视图，
           误关要重新点入口才回得来，不提供"点一下就走"的出口）。 -->
      <div class="m-titlebar">
        <span class="m-titlebar-title">{{ tabTitle }}</span>
      </div>

      <!-- 报告页签内的两段式分段控件。
           位置在 `.m-body` 之外（`.side-main` 层、标题栏之下）：`.m-body` 自己带
           padding 与 overflow-y:auto，分段塞进去会变成"内层再来一份 padding + 跟着内容滚走"。
           只有报告页签显示它，且两段内容常驻（v-show），切回来生成参数不丢。 -->
      <ReportSegmentBar v-if="tab === 'reports'" />

      <!-- 右列：页签内容区（页签根元素都带 class="m-body"，占满右列；
           覆盖的根是 `.cv`，由外壳套一层 `.m-body` 容器，见下） -->
      <!-- 五个页签一律 v-show 常驻挂载（不是 v-if）：各页签的筛选参数
           （时间窗 / 实体筛选 / 报告类型与天数）在拆分前的单组件里
           天然跨页签、跨开关持久，v-if 会在每次切换时把这些状态连同 DOM 一起丢掉。
           页签各自的加载时机由它们自己驱动（挂载即加载 / 切入时重拉），见各组件文件头。
           注：覆盖内部曾用 `v-if` 而不是 `v-show`，理由是"没打开过就不该白跑一次查询"。
           现在它自己就是一个页签，这个取舍由它自己的 watch 承担（见 CoveragePanel 文件头）。 -->
      <ResearchTimelineTab
        ref="timelineTabRef"
        v-show="tab === 'timeline'"
        @close="close"
        @goto-entity="onGotoEntity"
      />
      <ResearchReportsTab
        v-show="tab === 'reports'"
        :active="tab === 'reports'"
        @close="close"
      />
      <ResearchEntitiesTab
        v-show="tab === 'entities'"
        :focus="focusEntity"
        @entities-changed="onEntitiesChanged"
        @goto-coverage="tab = 'coverage'"
      />
      <!-- 主题：跨实体的研究对象。根元素自带 `.m-body`（与时间线 / 实体页签一致），
           故这里不再补容器 -->
      <ResearchTopicsTab ref="topicsTabRef" v-show="tab === 'topics'" @close="close" />
      <!-- 覆盖：与实体管理平级的页签。根节点套 `.m-body` 是本工作台的约定——
           外壳的 scoped 规则按这个类名给内边距与滚动，页签组件自身的根元素
           通常直接带它；CoveragePanel 的根是 `.cv`（它还要能被单独复用），
           所以这里由外壳补一层容器 -->
      <div v-show="tab === 'coverage'" class="m-body">
        <CoveragePanel :active="tab === 'coverage'" @goto-entities="tab = 'entities'" />
      </div>
      <ThesisPanel
        ref="thesisPanelRef"
        v-show="tab === 'theses'"
        v-model:segment="thesisSegment"
        :open-add="watchAddOpen"
        @open-article="onOpenThesisArticle"
        @goto-review="onGotoReview"
      />
      <!-- 待审：后台抽取的高风险事件。它自带 .m-body 根，与其余页签同构 -->
      <StagingPanel v-show="tab === 'staging'" />
    </div>

    <!-- 组装预览：叠在工作台之上（BaseModal 的 dialogStack 支持多层，Esc 先关上层）。
         内容是一页 markdown，复制的是原文——与「研究一页」共用同一个预览壳。
         放在 `side-main` 之外：它是本工作台的附属产物，
         不该受右列滚动容器约束，也不该在切页签时被重建。 -->
    <MarkdownPreviewModal
      :open="composeOpen"
      :title="composeTitle"
      :markdown="composeMarkdown"
      :loading="composeLoading"
      :error="composeError"
      :default-name="composeDefaultName"
      hint="这一页是骨架：标题 + 判据 + 正反证据 + 变更记录。复制的是 markdown 原文，粘到 Obsidian 里仍可重新排版。"
      @close="composeOpen = false"
    />
  </div>
</template>

<script setup lang="ts">
/**
 * 研究工作台内核组件
 *
 * # 职责
 * 只负责页签切换与跨页签编排：tab 条、五个页签组件（`ResearchTimelineTab` /
 * `ResearchReportsTab` / `ResearchEntitiesTab` / `CoveragePanel` / `ThesisPanel`）
 * 的挂载与协调。不关心自己被谁挂载（当前宿主是 `ResearchView`，
 * 随主屏视图 `v-if` 挂载），也不需要知道"我现在可见吗"——组件存在即可见。
 * 页签内部的表单状态、数据加载与临时提示都在各页签组件里（见各文件头的"挂载语义"一节）。
 *
 * # 为什么内核要独立成一个组件
 * 桌面化改版把研究工作台从弹窗提升为主屏一等公民（NavRail「研究」），
 * 而文章页的近工作台入口（研究事件 FAB、命令面板、来源回跳等）继续存在——
 * 它们最终都落到这同一个视图。入口多、实现只有一份：复制一份外壳必然漂移
 * （这个文件的前身已经在别处演示过四版反复返工的教训，见覆盖页签的注释）。
 *
 * # 关系图为何不在这里
 * 画布太小看不出长程结构，故关系图只在主屏全宽展示（`GraphView`，
 * 由 `uiStore.mainView === 'graph'` 驱动）；入口是 NavRail 与全局 `D` 键。
 *
 * # 跨页签协调（内核仅有的几处编排逻辑）
 * 1. 进入工作台时确保实体列表已加载——时间线的筛选下拉与实体页签共用这份数据；
 * 2. 实体页签的增删/启停/评分会让已加载的关系图过期：实体页签 emit
 *    `entities-changed`，内核据当前主屏视图决定"立即重算"还是"作废待重算"
 *    （见 {@link onEntitiesChanged}）；
 * 3. 返回来源：消费 `originTrail` 的返回凭据，把页签切到快照记的那一个，
 *    数据就绪后调该页签的 `restoreFrom`，成功才收掉来源记录（见 {@link settleReturn}）。
 *    之所以由内核做：它是唯一同时看得见"返回意图"与"页签实例"的地方，
 *    而且"页签必须先可见、再谈 scrollTop"这个顺序只有它能保证（见"进入工作台"一节）。
 */
import { ref, computed, onBeforeUnmount, onMounted } from 'vue'
import ResearchTimelineTab from './ResearchTimelineTab.vue'
import ResearchReportsTab from './ResearchReportsTab.vue'
import ResearchEntitiesTab from './ResearchEntitiesTab.vue'
import ResearchTopicsTab from './ResearchTopicsTab.vue'
import CoveragePanel from './coverage/CoveragePanel.vue'
import ThesisPanel from './thesis/ThesisPanel.vue'
import StagingPanel from './staging/StagingPanel.vue'
import ReportSegmentBar from './report/ReportSegmentBar.vue'
import MarkdownPreviewModal from './MarkdownPreviewModal.vue'
import { useResearchStore } from '@/stores/research'
import { useEntitiesStore } from '@/stores/entities'
import { useUiStore } from '@/stores/ui'
import { useReportPeriodStore, FocusReportError } from '@/stores/reportPeriod'
import { useOriginTrailStore, type OriginReturnTicket } from '@/stores/originTrail'
import { useThesesStore } from '@/stores/theses'
import { useStagingStore } from '@/stores/staging'
import { useTopicsStore } from '@/stores/topics'
import { consumeThesisOpen, THESIS_JUMP_EVENT, type ThesisSegment } from '@/utils/thesisJump'
import { originStaleText, thesisLabel, type ThesisLabelInput } from '@/utils/originLabel'
import { navigateToArticle } from '@/utils/navigateToArticle'
import { useToastStore } from '@/stores/toast'

const emit = defineEmits<{
  /** 内核要去别处了（打开原文 / 去复盘）：由宿主决定落到哪个视图 */
  (e: 'close'): void
}>()

const researchStore = useResearchStore()
const entitiesStore = useEntitiesStore()
const uiStore = useUiStore()
const reportStore = useReportPeriodStore()
const originTrail = useOriginTrailStore()
const thesesStore = useThesesStore()
const stagingStore = useStagingStore()
const topicsStore = useTopicsStore()
const toast = useToastStore()

/** 时间线页签：返回时由内核调它的 `restoreFrom`（展开项 + 滚动位置） */
const timelineTabRef = ref<InstanceType<typeof ResearchTimelineTab> | null>(null)
/** 论点页签：同上（重新打开那条论点详情 + 滚动位置） */
const thesisPanelRef = ref<InstanceType<typeof ThesisPanel> | null>(null)
/** 主题页签：只恢复滚动位置——主题详情是弹窗，关掉了就不该被"返回"重新弹开 */
const topicsTabRef = ref<InstanceType<typeof ResearchTopicsTab> | null>(null)

/** 当前 tab：timeline = 事件时间线；reports = 报告（含周期报告与研究报告两段）；
 *  entities = 实体管理（配置：盯谁）；coverage = 覆盖（台账：为什么盯、何时退出）；
 *  theses = 论点台账；staging = 抽取审核包（后台抽取的高风险事件） */
const tab = ref<'timeline' | 'reports' | 'entities' | 'topics' | 'coverage' | 'theses' | 'staging'>('timeline')

/**
 * 论点页签内的分段：判断 / 待跟
 *
 * 由内核持有而不是 `ThesisPanel` 自己记住：首页待办的「备忘到期」跳进来时
 * 要把它拨到「待跟」，而那时面板还没挂载（意图必须由接收方在确定能消费时取走）。
 */
const thesisSegment = ref<ThesisSegment>('theses')

/**
 * 落地后是否直接展开「记一条」表单
 *
 * 命令面板的「记一条待跟」用它。单向：面板只负责把它置真，
 * 用户在表单里点「取消」时由 `WatchNoteList` 自己收起，不回写这里——
 * 这个值表达的是"这次进入的意图"，不是"表单当前开着吗"。
 */
const watchAddOpen = ref(false)

/* ── 左列宽度可调（桌面应用的"面板可调"惯例）
   内核此前从 1000px 弹窗迁来：左列 148px 写死，全屏宿主下多余宽度只会变成
   留白，用户又没有任何调节手段（这正是"工作台太窄还不能调"的直接来源）。
   现在左列与内容区之间加一条可拖拽分隔条，宽度落 localStorage 记忆。
   报告阅读列的中文舒适行宽（420–630px）是排版原则，不参与此调节。 */
const NAV_W_KEY = 'wb_research_nav_w'
const NAV_W_MIN = 132
const NAV_W_MAX = 320
/** 左列宽度（布局像素）：读 localStorage，缺省 148（与旧写死值一致，视觉无跳变） */
const navWidth = ref(Math.min(NAV_W_MAX, Math.max(NAV_W_MIN, Number(localStorage.getItem(NAV_W_KEY)) || 148)))
let navResizeStart: { startX: number; startW: number; zoom: number } | null = null

/**
 * 按下左列分隔条：开始拖拽
 *
 * 与 App.vue 的 col-resizer 同一套约定：preventDefault 阻断 WebView 的原生
 * 文本选择；clientX 除以 `.app` 的 zoom 换算回布局像素（界面字体缩放开着时
 * 视觉像素 ≠ 布局像素，不换算会拖出倍速漂移）。
 */
function startNavResize(e: MouseEvent): void {
  e.preventDefault()
  const appEl = document.querySelector('.app')
  navResizeStart = {
    startX: e.clientX,
    startW: navWidth.value,
    zoom: Number(appEl ? getComputedStyle(appEl).zoom : 1) || 1,
  }
  document.body.style.cursor = 'col-resize'
  document.body.style.userSelect = 'none'
  window.addEventListener('mousemove', onNavResizeMove)
  window.addEventListener('mouseup', onNavResizeEnd)
}

/** 拖拽中：实时算新宽度并写回（带上下限） */
function onNavResizeMove(e: MouseEvent): void {
  if (!navResizeStart) return
  const delta = (e.clientX - navResizeStart.startX) / navResizeStart.zoom
  navWidth.value = Math.min(NAV_W_MAX, Math.max(NAV_W_MIN, navResizeStart.startW + delta))
}

/** 松手：落 localStorage 记忆，清理拖拽态 */
function onNavResizeEnd(): void {
  localStorage.setItem(NAV_W_KEY, String(navWidth.value))
  navResizeStart = null
  document.body.style.cursor = ''
  document.body.style.userSelect = ''
  window.removeEventListener('mousemove', onNavResizeMove)
  window.removeEventListener('mouseup', onNavResizeEnd)
}

onBeforeUnmount(() => {
  window.removeEventListener('mousemove', onNavResizeMove)
  window.removeEventListener('mouseup', onNavResizeEnd)
  window.removeEventListener(THESIS_JUMP_EVENT, onThesisJump)
})

/**
 * 实体页签的定位目标（时间线分组头点进来时设置）
 *
 * `seq` 自增而不是复用 `{ id }`：同一个实体连点两次时对象内容相同，
 * 子组件的 watch 会认为"没变化"而不滚动——用户明明又点了一次。
 */
const focusEntity = ref<{ id: number; seq: number } | null>(null)
let focusSeq = 0

/**
 * 时间线里点了实体名：切到实体管理并定位到那一行
 *
 * 只切页签 + 传目标，滚动与高亮由实体页签自己做（它才知道行在哪）。
 */
function onGotoEntity(entityId: number) {
  tab.value = 'entities'
  focusSeq += 1
  focusEntity.value = { id: entityId, seq: focusSeq }
}

/** 组装预览：是否打开、内容、加载与失败态 */
const composeOpen = ref(false)
const composeMarkdown = ref('')
const composeLoading = ref(false)
const composeError = ref('')
const composeTitle = ref('组装')
/** 另存为的默认文件名；实体名可能含 `/` `:` 等不能进文件名的字符，落盘前先净化 */
const composeDefaultName = ref('论点.md')

const tabTitle = computed(() => {
  const titles: Record<string, string> = {
    timeline: '事件时间线',
    reports: '报告',
    entities: '实体管理',
    topics: '主题',
    // 覆盖页签内部不再自带标题（CoveragePanel 已删掉那行 h3），页签名只在这里出现一次
    coverage: '覆盖',
    theses: '论点',
    staging: '待审',
  }
  return titles[tab.value] ?? '研究工作台'
})

/* ── 进入工作台
   本组件随主屏视图挂载（`App.vue` 用 `v-if` 切视图），"进入"就是 setup 与
   `onMounted`，不需要 `active` 这类"我现在可见吗"的 prop。

   两段的先后顺序是本文件唯一的硬约束，不要合并回一个 async 函数：
   · setup 段（同步）：消费待办意图、切好页签，必须在首次渲染之前完成——
     晚一步用户就会先看到上一个页签再"跳"过去，闪一下；
   · onMounted 段（异步）：等列表与实体就绪，再做需要页签实例的恢复。父组件的
     onMounted 晚于子页签的 onMounted，此时 `timelineTabRef` / `thesisPanelRef`
     才有值，子页签的首次拉取也已发起（`restoreFrom` 要等它落地）。

   ⚠ 切页签不能挪进 onMounted 段：那时子页签刚以 `v-show` 挂载，先读到的仍是
   `display: none` —— 滚动容器没有布局盒，`scrollTop = N` 被钳成 0、
   "是否在视野内"恒为真也不会补滚，结果是"回来了，但停在顶部"，
   而快照已被消费，无从补救。 */
const returning = originTrail.consumePendingReturn()
const pending = reportStore.consumePendingOpen()
// 命令面板点了「判断 / 证据」命中：落到论点页签并打开那一条。
// 与"报告 / 返回"二选一：一次打开只有一个落点，返回与报告优先（它们是显式动作）。
const pendingThesis = returning === null && pending === null ? consumeThesisOpen() : null

if (returning !== null) {
  // 返回：落点由快照决定，不看任何默认值
  tab.value = returning.restore.tab
  if (returning.restore.tab === 'reports') reportStore.setSegment('period')
} else if (pending !== null) {
  tab.value = 'reports'
  reportStore.setSegment('period')
}
if (pendingThesis !== null) {
  tab.value = 'theses'
  // 落点分段由意图带过来（首页待办的「备忘到期」要落在「待跟」）。
  // 缺省是判断台账——`requestThesisOpen` 的默认段。
  thesisSegment.value = pendingThesis.segment ?? 'theses'
  watchAddOpen.value = pendingThesis.openAdd === true
}

/**
 * 工作台已经开着时收到跳转意图
 *
 * setup 里的 `consumeThesisOpen()` 只在挂载那一刻跑一次。用户正在工作台里
 * 按 Ctrl/⌘K 点「记一条待跟」，`open-research` 不会让工作台重新挂载，
 * 意图就没人取——表现是"点了没反应"。这里就地消费同一条意图通道。
 *
 * 与 setup 那条路径共用 `consumeThesisOpen`（取走即清空），不会重复生效。
 */
function onThesisJump() {
  const intent = consumeThesisOpen()
  if (intent === null) return
  tab.value = 'theses'
  thesisSegment.value = intent.segment ?? 'theses'
  watchAddOpen.value = intent.openAdd === true
  if (intent.thesisId !== null) void thesesStore.openThesis(intent.thesisId)
}

onMounted(async () => {
  // 工作台已挂载期间收到的跳转意图（命令面板在研究视图里被唤起时走这条）
  window.addEventListener(THESIS_JUMP_EVENT, onThesisJump)

  // 时间线的实体筛选下拉与实体页签共用这份数据，可能尚未加载过
  if (entitiesStore.entities.length === 0) {
    await entitiesStore.loadEntities()
  }
  // 论点页签的小红点依赖 stats，而 stats 来自列表 → 进入时先拉一次，
  // 否则用户看不到"有反证要处理"这个信号（列表页签他自己会再拉，成本很小）
  if (thesesStore.list.length === 0) void thesesStore.loadList()
  // 待审角标同理：只拉条数不拉全量，用户没点进去就不该为几十条事件付一次查询
  void stagingStore.loadCount()
  // 时间线的主题筛选下拉要用主题库。不 await：主题是辅助筛选维度，
  // 它晚几百毫秒到不该拖住返回时的页签恢复（恢复比这几行更急）。
  if (topicsStore.topics.length === 0) void topicsStore.load()

  // ── ① 报告：真正打开（这里才需要列表与实体就绪）
  if (pending !== null) {
    try {
      await reportStore.focusReport(pending)
      // ── 送达即回收 ──
      // 一次返回的"清除"只落在成功分支里：清除动作若发生在会失败的转场之前，
      // 失败就等于用户既没有退回目标、也没有栏可点（`reportPeriod` 旧实现的原文教训）。
      // 位置快照由报告域自己消费（`PeriodReportReader` 的 watch），这里不碰。
      if (returning !== null) originTrail.clear()
    } catch (e) {
      // 位置快照必须就地消费：这条路径上阅读页没被打开（或已被 `closeReport`
      // 卸载），没有人会去消费它。留在 store 里会被下一次打开任意报告的
      // `immediate` 恢复命中 → 用户看到"打开报告 9 却被滚到 480、还闪了第 12 条"。
      reportStore.consumeRestore()
      // 两类失败必须分开处理，不能一律判死：
      // · 报告真的不存在（被删 / 被覆盖重生成）→ 转终态失效，栏留在原地；
      // · 列表加载失败等临时故障 → 不标 stale，栏保留，用户还能再点一次重试。
      //   `stale` 是终态、只有 ✕ 能收，把"网络抖了"标成终态等于把病根换个形式重演。
      if (isReportMissing(e)) {
        originTrail.markStale('report-missing')
      }
      // 退回列表：两种失败下都让用户能自己重选一份（报告不在时尤其必要）
      reportStore.closeReport()
      toast.show(e instanceof Error ? e.message : '该报告已不存在')
    }
  } else if (returning !== null && returning.restore.tab === 'reports') {
    // 报告返回却拿不到目标 ID（`requestOpen` 没被调用 / 快照残缺）：目标不可能打开
    originTrail.markStale('report-missing')
  }

  // ── ② 其余页签：交给页签自己恢复（展开项 / 详情 / 滚动位置）──
  // 放在各类 await 之后：列表与实体已就绪，页签也已可见（setup 段已切好），
  // 此时写 `scrollTop` 才有布局盒可写。
  if (returning !== null && returning.restore.tab !== 'reports') {
    await settleReturn(returning)
  }

  // ── ③ 命令面板要落到的判断（页签已在 setup 段切好）──
  // thesisId 为 null 表示"只切页签"（取自一条还没挂到任何论点的高亮），
  // 此时不打开任何详情——用 0 去打开会打一条查询不存在的记录
  if (pendingThesis !== null && pendingThesis.thesisId !== null) {
    void thesesStore.openThesis(pendingThesis.thesisId)
  }
})

/**
 * 把一次返回交给对应页签恢复
 *
 * # 为什么由内核派发、而不是各页签自己 watch 快照
 * 页签不知道"这次可见是一次返回"（凭据已被内核消费），也不该知道别的页签怎么恢复。
 * 内核是唯一同时看得见"意图"与"页签实例"的地方，而且它已经在 ① 里把页签切好了，
 * 恢复的 DOM 前提由它保证——这个顺序不该分散到三个组件里各写一遍。
 */
async function settleReturn(ticket: OriginReturnTicket): Promise<void> {
  const restore = ticket.restore
  const result =
    restore.tab === 'timeline'
      ? await timelineTabRef.value?.restoreFrom(restore)
      : restore.tab === 'theses'
        ? await thesisPanelRef.value?.restoreFrom(restore)
        : restore.tab === 'topics'
          ? await topicsTabRef.value?.restoreFrom(restore)
          : undefined

  if (result === undefined) {
    // 覆盖 / 实体：本期没有产出这两类来源的入口（`push` 从不写这两个 tab）。
    // 真出现了也不留一条无法交付的栏——一个点不动的入口比没有入口更糟
    originTrail.clear()
    return
  }
  if (result.ok) {
    originTrail.clear()
    return
  }
  if (result.kind === 'missing') {
    // 终态：目标真的没了。栏留在原地转失效态，✕ 是唯一出口
    const reason = restore.tab === 'timeline' ? 'event-missing' : 'thesis-missing'
    originTrail.markStale(reason)
    toast.show(originStaleText(reason))
    return
  }
  // 临时故障：栏保留，用户可以再点一次（标死就等于"失败即失联"）
  toast.show(result.message ?? '返回失败，请稍后再试')
}

/**
 * 这次失败是不是"报告真的没了"
 *
 * 优先读错误类型上的 `kind`（`FocusReportError` 由 `focusReport` 抛出）——
 * 文案会变、类别不会。字符串比对只作兜底：将来若有别处抛同样的旧文案，行为不变。
 */
function isReportMissing(e: unknown): boolean {
  if (e instanceof FocusReportError) return e.kind === 'missing'
  return e instanceof Error && e.message === '该报告已不存在'
}

/**
 * 请求离开工作台
 *
 * 生成期间拦下离开（决策⑬：P0–P2 先阻塞），但必须给一次反馈——
 * 三条离开路径（Esc / 点 ✕）全被静默吃掉时，用户会以为应用卡死。
 *
 * # 这里只发 close 意图，不重置任何内部状态
 * 不要顺手写 `tab = 'timeline'` 或 `closeReport()`：DESIGN §4.6.2 明确要求
 * 「上次停留处」保留（"刚离开又回来，期望回到同一份；每次都回列表等于每次重新找"），
 * §4.6.4 的退出表里 Esc / 点 ✕ 的副作用只有「焦点归还触发元素」，
 * 不含任何状态清理。
 *
 * 页签与报告面板的状态本来就能跨进出存活（页签 `v-show` 常驻的隐式契约），
 * 清掉才是破坏。误触的代价因此只剩"重新进入一次"，而不是
 * "页签归零 + 报告正文清空 + 找回原来那份"。
 *
 * 配套改动：报告列表的刷新条件已扩为 `active || open`，
 * 见 `ResearchReportsTab` 对应 watch 的注释。
 */
function close() {
  if (reportStore.generating) {
    toast.show('正在生成报告，请稍候')
    return
  }
  emit('close')
}

/**
 * 实体页签变更实体（增删 / 启停 / 评分）后，让已加载的关系图失效
 *
 * 关系图现在只在主屏全宽展示（本工作台内已无图页签），故这里按当前主屏视图分流：
 * - 主屏正显示关系图（`mainView === 'graph'`）→ 立即重算，用户切走即看到
 *   与新实体集合一致的图；
 * - 否则把已加载的图作废（`invalidateGraph`）→ 下次进入主屏图视图时由
 *   `GraphView` 的 onMounted 重算，避免用户没在看图时白跑一次全库扫描。
 */
function onEntitiesChanged() {
  if (uiStore.mainView === 'graph') void researchStore.reloadGraph()
  else researchStore.invalidateGraph()
}

/**
 * 论点详情里点了「打开原文」
 *
 * 复刻报告页签的做法：先记来源快照 → 发 close 意图 → 切主屏阅读区 → 选中该文章。
 * 不在这里做"就地预览"是因为论点详情已经占满右列，再叠一层预览
 * 会把"证据快照"和"原文"挤在同一个窄栏里，两边都不好看。
 *
 * # 为什么文案要用事件带上来的快照，而不是读 `thesesStore.detail`
 * `ThesisPanel` 收到子组件的这个事件后会立刻 `closeThesis()`（详情不能留在内存里
 * 影响下次打开），所以本函数执行时 `detail` 已经是 null。论点快照必须在关闭之前取，
 * 这是 `ThesisDetail` 把它放进事件参数的原因。
 */
async function onOpenThesisArticle(
  articleId: number,
  meta: { scrollTop: number; thesis: ThesisLabelInput },
) {
  originTrail.push({
    kind: 'thesis',
    key: `thesis:${meta.thesis.id}`,
    label: thesisLabel(meta.thesis),
    articleId,
    restore: {
      tab: 'theses',
      scrollTop: meta.scrollTop,
      thesisId: meta.thesis.id,
    },
    stale: null,
  })
  emit('close')
  uiStore.setMainView('articles')
  // 切源 + 打开 + 定位：与报告引用、时间线来源、仪表盘、命令面板同一条编排
  await navigateToArticle(articleId)
}

/**
 * 论点页签里点了「本周复盘」
 *
 * 复盘是独立主屏视图（PRD-05：它有会话状态），所以这里必须**先发 close 意图、
 * 再切视图**。close 的去向由宿主决定（当前落回文章视图），本组件不越权。
 *
 * 用 `setMainView('review')` 而非 `toggleReviewView()`：这里表达的是确定意图，
 * 若用户恰好在复盘页打开研究工作台再点这个按钮，toggle 会把他送回文章列表
 * ——"点了去复盘，结果到了文章列表"是最难解释的一类 bug。
 */
function onGotoReview() {
  emit('close')
  uiStore.setMainView('review')
}

/**
 * 打开「组装」预览
 *
 * # 为什么不做"先选一条论点"的选择器
 * 组装的对象几乎总是刚看过的那条判断。多一层选择弹窗，等于为了低频的
 * "换一条导出"给高频路径加一次点击。这里的目标顺序是：
 * 显式传入的 id（将来论点详情里的按钮） → 最近打开的论点 → 列表第一条
 * （列表已按"观察中优先、最近动作倒序"，第一条就是最该处理的）。
 *
 * 预览是只读的，选错了代价只是关掉重来——这个代价远小于多一层弹窗。
 */
async function openCompose(thesisId?: number) {
  const target = thesisId ?? thesesStore.detail?.thesis.id ?? thesesStore.list[0]?.id
  if (target === undefined) {
    toast.show('还没有论点：先在「论点」页签写一条判断，再来组装。')
    return
  }

  composeOpen.value = true
  composeLoading.value = true
  composeError.value = ''
  composeMarkdown.value = ''

  // 标题先按已知信息给出来，别等 IPC 回来再改——否则弹窗标题会跳一下
  const known =
    thesesStore.detail?.thesis.id === target
      ? thesesStore.detail.thesis
      : thesesStore.list.find(t => t.id === target)
  composeTitle.value = known ? `组装：${known.entityName}` : '组装'
  // 文件名只保留实体名：判断原文可能很长且带标点，做文件名会变成一长串乱码
  composeDefaultName.value = known
    ? `论点-${known.entityName.replace(/[\\/:*?"<>|]/g, '_')}.md`
    : '论点.md'

  try {
    composeMarkdown.value = await thesesStore.composeMarkdown(target)
  } catch (e) {
    // Tauri 的 reject 是字符串不是 Error，两种都要接住
    composeError.value = e instanceof Error ? e.message : String(e)
  } finally {
    composeLoading.value = false
  }
}
</script>

<style scoped>
/* 根容器：占满宿主给的空间。宿主（`ResearchView`，`.app-body` 剩余区）
   把本组件当唯一的 flex 子项，width/height 100% 即可。 */
.workbench {
  width: 100%;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: row;
  overflow: hidden;

  /* 排版尺度别名：与 BaseModal 的同名定义逐字一致。
     本工作台是全屏视图、没有弹窗外壳，这组变量在这里是唯一来源。 */
  --fs-modal-title: var(--fs-xl);
  --fs-modal-section: var(--fs-lg);
  --fs-modal-body: var(--fs-md);
  --fs-modal-label: var(--fs-sm);
  --fs-modal-meta: var(--fs-xs);
  --fs-modal-num: var(--fs-2xl);
  --lh-modal-title: 1.35;
  --lh-modal-section: 1.5;
  --lh-modal-body: 1.65;
  --lh-modal-label: 1.4;
  --lh-modal-meta: 1.5;
  --lh-modal-num: 1.1;
}

/* 左列：标题 + 纵排页签（与 SettingsModal 的 side 布局同构）。
   宽度可调：默认 148（与旧写死值一致），拖拽范围 132–320，见脚本区 NAV_W_* */
.side-nav {
  width: var(--wb-nav-w, 148px);
  flex-shrink: 0;
  border-right: none;
  display: flex;
  flex-direction: column;
}
/* 分隔条：默认隐形（右邻边框由它自己画），悬停/拖拽时亮出主色细条 */
.side-resizer {
  width: 4px;
  flex-shrink: 0;
  cursor: col-resize;
  background: linear-gradient(to right, transparent 0 2px, var(--shell-hair) 2px 3px, transparent 3px);
}
.side-resizer:hover,
.side-resizer:active {
  background: var(--primary-tint);
}
.side-head {
  display: flex;
  align-items: center;
  padding: var(--sp-4);
}
.side-head h3 {
  margin: 0;
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
  /* 原先还有一处负字距（-0.01em）—— 负字距是给拉丁字母排紧的手法，
     汉字字面本身满格，压字距只会让笔画粘连，已删。 */
}

/* 纵排页签：左对齐文字 + 圆角悬浮态；激活态用主题色描一层浅底。
   flex + min-height: 0 让页签列自己成为可滚区（与 SettingsModal 同构） */
.side-tabs {
  display: flex;
  flex: 1 1 auto;
  min-height: 0;
  flex-direction: column;
  gap: var(--sp-05);
  padding: 0 var(--sp-2) var(--sp-3);
  overflow-y: auto;
}
.side-tab {
  text-align: left;
  border: none;
  background: none;
  padding: var(--sp-15) var(--sp-3);
  font-size: var(--fs-modal-label);
  font-weight: 500;
  color: var(--text-secondary);
  cursor: pointer;
  border-radius: var(--r-md);
  font-family: inherit;
  /* 原先用 all 过渡 —— 会连带过渡布局属性（padding 一变就演一遍重排），
     且整条覆盖了全局 button 基线的六属性过渡，于是同一屏里关闭钮 220ms、页签 150ms。
     只列真正会变的两个属性，并用 T1 档。 */
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.side-tab:hover { background: var(--fill); color: var(--text-primary); }
.side-tab.active { background: var(--primary-tint); color: var(--primary-text); font-weight: 500; }
/* 分组标题（「台账」/「工作流」）：只切分语义，不该看起来像能点。
   比页签小一号、无 hover、不可聚焦——它没有 role，本来也不是控件 */
.side-group {
  margin: var(--sp-2) 0 0;
  padding: 0 var(--sp-3);
  font-size: var(--fs-modal-meta);
  font-weight: 500;
  color: var(--text-tertiary);
}
.side-group:first-child { margin-top: 0; }
/* 跳转项（「复盘」「组装」）：它们不在本容器里，故没有 active 态。
   hover 时给主色，暗示"点了会去别处"而不是"切到本站的另一个视图" */
.side-tab.action:hover { color: var(--primary); }
.side-jump {
  margin-left: var(--sp-05);
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
/* 页签上的"有待处理反证"提示点。
   不用数字：这个数只是"该去看一眼"的信号，具体几条在列表里更清楚，
   而左列只有 148px，挂数字会把页签文字挤到换行。 */
.side-dot {
  display: inline-block;
  width: 6px;
  height: 6px;
  margin-left: var(--sp-05);
  border-radius: 50%;
  background: var(--danger);
  vertical-align: middle;
}

/* 「待审」的条数角标。
   与论点的 `.side-dot` 刻意不同：那个数（有几条反证）只是"该去看一眼"的信号，
   而待审是一个**队列**——1 条和 40 条的处理方式完全不同（前者顺手点掉，
   后者要专门留时间），只给一个点等于把最该被看见的量藏起来。
   数字不做成实色徽标：左列只有 148px，实色块会把「待审」两个字挤到换行。 */
.side-count {
  margin-left: var(--sp-05);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  color: var(--text-tertiary);
}

/* 右列：页签内容区。页签组件的根元素（class="m-body"）会带上本组件的
   作用域属性，故这条父级 scoped 规则能命中各页签的根容器（子组件根元素继承
   父 scope id）。覆盖的根是 `.cv`，由外壳在模板里套一层 `.m-body`。
   激活的页签靠 flex:1 占满剩余高度。 */
.side-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
/* 固定标题栏：不随内容滚动 */
.m-titlebar {
  height: 40px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  padding: 0 var(--sp-5);
  border-bottom: 1px solid var(--border);
}
.m-titlebar-title {
  /* 右列栏头是"区块标题"级别：原为 14/600，与正文 14/400 同号，
     靠字重撑层级在中文里读不出来（500/600 常回落 400）。 */
  font-size: var(--fs-modal-section);
  font-weight: 600;
  line-height: var(--lh-modal-section);
  color: var(--text-primary);
}
.m-body {
  /* 页签根元素（class="m-body"）由外壳统一给内边距与滚动，
     参数条 / 工具条等首行内容因此不会贴到标题栏下沿 */
  padding: var(--sp-2) var(--sp-5) var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
  overflow-y: auto;
  overscroll-behavior: contain;
  flex: 1;
  /* min-height: 0 缺了 flex:1 就白给：flex 子项默认 min-height:auto，
     内容比容器高时它不会收缩，overflow 永远不触发，多出来的行直接被
     宿主的 overflow:hidden 切掉且滚不到。放大字号后最容易暴露。 */
  min-height: 0;
}
</style>
