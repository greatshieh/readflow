<template>
  <!-- 主屏关系图视图：占满订阅栏右侧的全部宽度（App.vue 在 mainView === 'graph'
       时以本组件替换文章列表栏 + 正文栏）。参数、数据与重算动作都收在
       researchStore；这是关系图唯一的渲染位（弹窗内已不再有图页签）。 -->
  <div class="graph-view">
    <!-- 参数条：与弹窗图页签同一组控件，改参数两处同步生效 -->
    <div class="graph-bar">
      <h3 class="graph-title">实体关系图</h3>
      <!-- 时间窗：离散选项 + 自定义滑块，两者绑定到同一个值 -->
      <div class="graph-days-control">
        <AppSelect v-model="researchStore.graphDays" :options="researchStore.graphDayOptions" width="auto" title="时间窗" />
        <!-- 自定义天数滑块：仅在非预设值（0=全部）时显示，允许用户精确设定 -->
        <input
          v-if="!isGraphDaysPresets(researchStore.graphDays)"
          type="range"
          min="1"
          max="365"
          step="1"
          :value="researchStore.graphDays"
          class="graph-days-slider"
          @input="onGraphDaysSliderInput($event)"
          title="自定义时间窗天数"
        />
        <span v-if="!isGraphDaysPresets(researchStore.graphDays)" class="graph-days-value">
          {{ researchStore.graphDays }} 天
        </span>
      </div>
      <AppSelect
        v-model="researchStore.graphMinWeight"
        :options="researchStore.graphWeightOptions"
        width="auto"
        title="最小共现数"
      />
      <span class="graph-stat">{{ graphStatText }}</span>
      <button
        class="btn btn-secondary btn-sm"
        @click="researchStore.reloadGraph()"
        :disabled="researchStore.graphLoading"
      >
        {{ researchStore.graphLoading ? '计算中…' : '重新计算' }}
      </button>
      <!-- spacer 把返回按钮推到最右：参数在左、退出在右，视觉上分成两组 -->
      <span class="graph-bar-spacer"></span>
      <button class="btn btn-default btn-sm" @click="backToArticles">返回文章</button>
    </div>

    <p v-if="researchStore.graphError" class="graph-error">{{ researchStore.graphError }}</p>

    <!-- 画布状态：
         - 已有图（含重算中的旧图）：直接渲染。重算中旧图降透明 + 右上角悬浮
           "正在重新计算" 提示条（桌面惯例：参数调整不闪屏，旧图保持可参照，
           完成后自动替换）；期间禁用交互，防止在过期布局上拖节点/平移。
         - 无图且加载中：居中 spinner + 阶段文案。骨架屏在这里不可用——
           .state-block 是 align-items:center 的纵排，空内容 .sk-line 宽度收缩
           为 0（其它宿主都是在 scoped 里显式给宽度才可见），且全库扫描是
           "计算"而非"列表填充"，转圈 + 文案比假列表行更贴切。
         - 无图且未在加载：空态引导。 -->
    <div class="graph-stage">
      <EntityGraph
        v-if="hasGraph"
        :nodes="researchStore.graph!.nodes"
        :edges="researchStore.graph!.edges"
        class="graph-canvas"
        :class="{ stale: researchStore.graphLoading }"
      />
      <div v-else-if="researchStore.graphLoading" class="state-block">
        <span class="ai-spinner graph-loading-spinner"></span>
        <p>正在扫描{{ graphDaysLabel }}的文章，计算实体共现关系…</p>
        <p class="state-hint">全库扫描可能需要数秒，完成后自动展示</p>
      </div>
      <div v-else class="state-block">
        <p>暂无可展示的实体关系</p>
        <p class="state-hint">
          两个实体必须同时出现在同一篇文章的标题或摘要里才会连线。可在研究工作台的「实体管理」里
          多添加几个关注实体，或把时间窗放宽到「全部」后重试。
        </p>
      </div>
      <!-- 重算提示条：仅当旧图仍在展示时出现（首次加载走上面的整块 spinner 态）。
           挂在 stage 顶部居中，不遮画布主体；"完成后自动替换"管理预期。 -->
      <div v-if="researchStore.graphLoading && hasGraph" class="graph-reloading-chip">
        <span class="ai-spinner graph-chip-spinner"></span>
        正在重新计算{{ graphDaysLabel }}的关系图，完成后自动替换
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 主屏关系图视图
 *
 * # 职责
 * 把实体共现关系图以全屏展示——弹窗里的画布太小，看不出长程结构，故关系图
 * 只在主屏出现（研究工作台内已无图页签）。
 * 这是主屏的一种"内容模式"（与文章阅读互斥）：App.vue 在 `uiStore.mainView`
 * 为 `'graph'` 时以本组件替换文章列表栏与正文栏，并经由 `.app.main-graph`
 * 一并隐藏订阅栏，使图独占整屏；`'articles'` 时恢复三栏。
 * 入口是「···更多」菜单与全局 `D` 键。
 *
 * # 数据来源与失效
 * 参数（时间窗 / 最小共现数）、图数据与重算动作全部收在 `researchStore`。
 * 关注实体集合被改动（实体页签增删 / 启停 / 评分）时，`ResearchWorkbench` 的
 * `onEntitiesChanged` 会调 `invalidateGraph()` 把图作废（若本视图此刻可见则直接重算），
 * 故 onMounted 只需在 `graph === null` 时拉一次数据即可闭环。
 *
 * # 数据加载时机
 * 挂载时图尚未加载过（`graph === null`）才重算一次；已加载过则直接复用
 * store 里的现成结果。
 * 参数变化的监听用 `watch` + `immediate: false`：挂载时的首次加载由
 * onMounted 显式触发，二者不重叠。
 */
import { computed, onMounted, watch } from 'vue'
import AppSelect from './AppSelect.vue'
import EntityGraph from './EntityGraph.vue'
import { useResearchStore } from '@/stores/research'
import { useUiStore } from '@/stores/ui'

const researchStore = useResearchStore()
const uiStore = useUiStore()

/** 预设时间窗选项的值集合，用于判断当前值是否来自滑块 */
const GRAPH_DAYS_PRESETS = [7, 30, 90, 0] as const
const isGraphDaysPresets = (v: number): boolean => GRAPH_DAYS_PRESETS.some((n) => n === v)

/** 关系图是否有可渲染的内容（节点非空才算有图） */
const hasGraph = computed<boolean>(() => (researchStore.graph?.nodes.length ?? 0) > 0)

/** 加载/重算文案里的时间窗描述（0 = 全部文章），如「近 30 天」「全部文章」 */
const graphDaysLabel = computed<string>(() => {
  const d = researchStore.graphDays
  return d === 0 ? '全部文章' : `近 ${d} 天`
})

/** 关系图统计文案：节点数 / 边数 / 参与扫描的文章数，截断时追加说明 */
const graphStatText = computed<string>(() => {
  const g = researchStore.graph
  if (!g) return ''
  const base = `${g.nodes.length} 个实体 · ${g.edges.length} 条关系 · 已分析 ${g.scanned_articles} 篇`
  return g.truncated ? `${base}（仅显示共现最强的一部分）` : base
})

/** 回到文章阅读（App.vue 恢复三栏渲染） */
function backToArticles() {
  uiStore.setMainView('articles')
}

/**
 * 滑块输入回调：把滑块当前值同步到 store 的 graphDays，立即触发重算
 *
 * 注意：此处不设节流——滑块是用户主动拖动的连续交互，每次 input 事件
 * 都直接写入 store 并触发 watch，watch 里再决定是否需要重新拉后端数据。
 * 实际后端扫描成本由 researchStore.reloadGraph() 统一承担。
 *
 * @param ev - range input 的 DOM 事件
 */
function onGraphDaysSliderInput(ev: Event): void {
  const val = parseInt((ev.target as HTMLInputElement).value, 10)
  if (!isNaN(val)) researchStore.graphDays = val
}

// 挂载时首次加载：只在本会话从未算过图时触发，避免重复全库扫描
onMounted(() => {
  if (researchStore.graph === null) researchStore.reloadGraph()
})

// 参数变化即重算：本视图必然可见（它挂载着才会改参数），无需额外守卫
watch(
  () => [researchStore.graphDays, researchStore.graphMinWeight],
  () => researchStore.reloadGraph()
)
</script>

<style scoped>
/* 视图容器：占满 .app-body 中 FeedPanel 右侧的全部空间（对齐 ArticleColumn
   的 flex 布局约定）；overflow hidden 与弹窗内的画布页签同理——平移缩放
   由画布内部处理，外层滚动条只会打架 */
.graph-view {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
  padding: var(--sp-4) var(--sp-5);
  overflow: hidden;
  background: var(--surface);
}

.graph-title {
  margin: 0;
  font-size: var(--fs-base);
  font-weight: 600;
  color: var(--text-primary);
}

/* 把「返回文章」推到参数条最右端 */
.graph-bar-spacer {
  flex: 1;
}

/* 时间窗控件组：下拉 + 可选的自定义滑块 */
.graph-days-control {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
}

/* 自定义天数滑块：宽度固定，仅当值不在预设集合时才显示 */
.graph-days-slider {
  width: 100px;
  accent-color: var(--primary);
  cursor: pointer;
}

.graph-days-value {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  min-width: 3ch;
}

/* 主屏空间充裕，画布的 min-height 兜底可以比弹窗里更宽松
   （全局 .graph-stage 的 260px 在此足够，无需覆盖） */

/* 重算提示条以 stage 为定位上下文（挂顶部居中，不遮画布主体） */
.graph-stage {
  position: relative;
}

/* 重算中的旧画布：降透明示意"这是过期数据"，同时切断交互——
   在过期布局上拖节点/平移的落点会被完成后到来的重建悄悄吞掉 */
.graph-canvas {
  transition: opacity var(--m-tap) var(--m-ease-out);
}
.graph-canvas.stale {
  opacity: 0.35;
  pointer-events: none;
}

/* 首次加载的 spinner：全局 .ai-spinner 是 12px 的行内小圈，
   整块加载态居中展示需要放大一号 */
.graph-loading-spinner {
  width: 22px;
  height: 22px;
  margin-bottom: var(--sp-2);
}

/* 重算提示条：半透明胶囊悬浮在画布顶部居中，与浮层同一套视觉语言 */
.graph-reloading-chip {
  position: absolute;
  top: var(--sp-3);
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-1) var(--sp-3);
  border: 1px solid var(--border);
  border-radius: var(--r-pill);
  background: color-mix(in srgb, var(--surface) 82%, transparent);
  backdrop-filter: blur(8px);
  color: var(--text-secondary);
  font-size: var(--fs-xs);
  pointer-events: none;
  white-space: nowrap;
}
.graph-chip-spinner {
  width: 11px;
  height: 11px;
}
</style>
