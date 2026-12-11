<template>
  <!-- 论点面板：分段（判断 / 待跟）+ 列表 ↔ 详情的切换容器。
       为什么用"同层切换"而不是"详情另开弹窗"：
       论点详情里最常见的事情是摘证据、跳原文、再回来接着看——
       如果详情是叠在列表上的第二个弹窗，返回时列表的滚动位置与筛选会被重排，
       用户会反复"找回我刚才看的是哪一条"。同层切换只换内容区，没有这个代价。

       必须有**单个根元素**：外壳用 `v-show` 控制本页签显隐，多根组件上
       `v-show` 不生效（Vue 只在单根上应用运行时指令）。 -->
  <div class="tp">
    <!-- 分段控件放在容器这一层而不是 ThesisList 里：它切的是**整个页签**的两种内容，
         塞进列表组件会变成"列表自己有个开关"，而待跟那一段根本没有列表。 -->
    <ThesisSegmentBar v-model="segment" />

    <!-- 「待跟」段：备忘录与判断是同一件事的两个成熟度，但内容完全不同，
         故用 v-if 切而不是 v-show 常驻——两段各自有滚动位置与展开态，
         常驻挂载会让"切回来还在原处"变成"切回来看到的是另一段的状态"。 -->
    <WatchNoteList v-if="segment === 'watch'" :open-add="props.openAdd" />

    <ThesisDetail
      v-else-if="store.detail"
      ref="detailRef"
      :thesis-id="store.detail.thesis.id"
      :auto-edit="autoEdit"
      @back="back"
      @open-article="onOpenArticle"
      @deleted="onDeleted"
      @edit-consumed="autoEdit = false"
    />
    <ThesisList v-else @goto-review="emit('goto-review')" @edit="onEdit" />
  </div>
</template>

<script setup lang="ts">
/**
 * 论点面板（页签容器）
 *
 * # 职责
 * 在「论点列表」与「论点详情」之间切换，把子组件的事件往上抛给研究工作台内核
 * （`ResearchWorkbench`），并在"从原文返回"时把详情与滚动位置恢复回来。
 * 同时承载「判断 / 待跟」两段的分段切换。
 *
 * # 切换依据
 * `store.detail` 是否为 null：null = 列表，非 null = 详情。
 * 不用本地 `selectedId`：列表项点击直接 `store.openThesis(id)`，
 * 详情里删除论点会把 `detail` 置空 —— 两处都只改 store，容器不需要再记一份。
 * 多一份本地状态就多一条"本地与 store 不一致"的路径。
 *
 * # 为什么详情用 v-if 而列表不用
 * 详情每次打开都要重新拉数据并聚焦标题，v-if 保证重新挂载（重新执行
 * `bootstrap`）。列表保持挂载，从详情返回时筛选与滚动位置都还在。
 *
 * # 为什么恢复逻辑在容器这一层
 * 恢复要按 `thesisId` 先把详情打开（这是 store 的事），再去滚详情自己的容器
 * （这是详情组件的事）。两件事分别属于两侧，只有容器同时看得见两者。
 *
 * # 分段为什么用 v-model 而不是 prop
 * 外壳（`ResearchWorkbench`）需要在"从首页待办跳进来"时把它拨到「待跟」，
 * 用户自己点的时候又要能改回来——两个方向都要通，所以走双向绑定。
 */
import { nextTick, ref } from 'vue'
import { useThesesStore } from '@/stores/theses'
import type { OriginRestore, OriginRestoreResult } from '@/stores/originTrail'
import type { ThesisLabelInput } from '@/utils/originLabel'
import type { ThesisSegment } from '@/utils/thesisJump'
import { restoreScrollTop } from '@/utils/scrollRestore'
import ThesisList from './ThesisList.vue'
import ThesisDetail from './ThesisDetail.vue'
import ThesisSegmentBar from './ThesisSegmentBar.vue'
import WatchNoteList from '@/components/watch/WatchNoteList.vue'

const store = useThesesStore()

const props = defineProps<{
  /**
   * 落地时是否直接展开「记一条」表单
   *
   * 来自命令面板的「记一条待跟」：记是冲动，入口必须在一步之内。
   * 单向——面板不接收回写，用户点「取消」由 `WatchNoteList` 自己收起。
   */
  openAdd?: boolean
}>()

/** 当前分段：判断台账 / 待跟踪备忘录 */
const segment = defineModel<ThesisSegment>('segment', { default: 'theses' })

/** 详情组件实例：只为取它的滚动容器（恢复位置用） */
const detailRef = ref<InstanceType<typeof ThesisDetail> | null>(null)

/**
 * 「打开即进入编辑态」的一次性意图
 *
 * 来自列表右键「改判断」。详情消费后抛 `edit-consumed` 把它复位——不复位的话，
 * 用户接着打开别的论点会跟着自动进编辑态，而那时他只是想看一眼。
 */
const autoEdit = ref(false)

const emit = defineEmits<{
  /**
   * 需要打开原文：交给外壳决定是关弹窗跳主屏，还是就地预览
   *
   * 第二个参数是"跳转现场"（滚动量 + 论点快照），原样透传：
   * 本容器不解释它，只保证它在 `closeThesis()` **之前**已经被取出来。
   */
  (e: 'open-article', articleId: number, meta: { scrollTop: number; thesis: ThesisLabelInput }): void
  /** 请求进入复盘页：透传自列表，由外壳负责关弹窗 + 切主屏视图 */
  (e: 'goto-review'): void
}>()

/**
 * 返回列表
 *
 * 必须先清 `store.detail` 再抛事件：容器是按 `detail` 决定渲染谁，
 * 只抛事件不清 store 会一直停在详情页（父组件"收下事件但界面没动"）。
 */
function back() {
  autoEdit.value = false
  store.closeThesis()
}

/**
 * 详情里点了「打开原文」
 *
 * @param articleId - 文章 ID
 * @param meta - 详情页给出的跳转现场（滚动量 + 论点快照）
 */
function onOpenArticle(
  articleId: number,
  meta: { scrollTop: number; thesis: ThesisLabelInput },
) {
  store.closeThesis()
  emit('open-article', articleId, meta)
}

/** 论点被删除后回列表 */
function onDeleted() {
  autoEdit.value = false
  store.closeThesis()
}

/**
 * 列表右键「改判断」
 *
 * 先置意图再开详情：详情是 `v-if` 挂载的，`autoEdit` 必须在 `bootstrap` 跑之前
 * 就已经为 true，否则详情挂载时读到的是 false，意图白费。
 *
 * @param id - 要编辑的论点 ID
 */
function onEdit(id: number) {
  autoEdit.value = true
  void store.openThesis(id)
}

/**
 * 从快照恢复页签（外壳在进入工作台、数据就绪后调用）
 *
 * # 为什么失败不一律判"目标不存在"
 * `openThesis` 把两种完全不同的失败收进同一句错误串：论点真的没了、IPC 挂了。
 * 判死会让"网络抖一下"变成"这条论点再也回不去"（栏转失效态、只剩 ✕）。
 * 所以这里一律按**临时故障**上报：栏留着，用户可以再点一次，也可以 ✕ 收掉。
 * 代价是"论点被删"时用户会多看到一次失败提示——比丢失整个返回入口轻得多。
 *
 * # 顺序
 * 先 `openThesis`（详情是 v-if，数据到位才有容器），再 `nextTick` 等挂载，
 * 最后写滚动量；反序会滚到一个还不存在的元素上，静默无效。
 *
 * @param restore - 来源快照里的恢复指令（`thesisId` 为 null 时无从恢复）
 * @returns `ok` 表示已恢复；`transient` 带上可直接 toast 的原因
 */
async function restoreFrom(restore: OriginRestore): Promise<OriginRestoreResult> {
  const id = restore.thesisId
  if (id === null || id === undefined) return { ok: false, kind: 'missing' }
  // 返回的是"我刚才在看的那条判断"：落在判断段，否则详情被待跟段挡在下面，
  // 用户会看到备忘录列表而找不到自己要回的那条。
  segment.value = 'theses'
  await store.openThesis(id)
  if (store.detail?.thesis.id !== id) {
    return { ok: false, kind: 'transient', message: store.error || '这条论点打不开，请稍后再试' }
  }
  await nextTick()
  await restoreScrollTop(() => detailRef.value?.getScrollEl() ?? null, restore.scrollTop)
  return { ok: true }
}

defineExpose({ restoreFrom })
</script>

<style scoped>
/* 容器：分段条常驻在上，内容区占满剩余高度。
   `flex: 1; min-height: 0` 是让内部滚动容器能收缩的关键——少了 min-height:0，
   flex 子项不会被压缩，内容会溢出而不是滚动。 */
.tp {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
</style>
