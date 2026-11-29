<template>
  <!-- 研究工作台弹窗外壳：BaseModal 容器 + 共用内核。
       五个页签（时间线 / 报告 / 实体 / 覆盖 / 论点）的全部实现与协调逻辑
       在 ResearchWorkbench.vue——本文件只剩弹窗壳，两种宿主（弹窗 / 主屏全屏）
       共享同一份内核，避免复制漂移。
       layout="side"：固定高度弹窗，切页签不再跳变；tab 竖排在左列。
       close-on-overlay=false：这是长会话工作台，误关要重新点入口才回得来（无快捷键），
       而遮罩点击只是"点偏了"，不是意图——出口只留 Esc 与右上角 ✕（见 BaseModal 注释）。
       主屏全屏形态见 ResearchView.vue（NavRail「研究」入口）。 -->
  <BaseModal
    :open="open"
    title="研究工作台"
    layout="side"
    side-wide
    :close-on-overlay="false"
    @close="requestClose"
  >
    <ResearchWorkbench :active="open" closable @close="emit('close')" />
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 研究工作台弹窗组件（外壳）
 *
 * # 职责
 * 只负责弹窗外壳：BaseModal 容器与 close 事件转发。工作台的页签切换、
 * 跨页签协调、返回来源恢复逻辑全部在 {@link ResearchWorkbench} 内核里。
 *
 * # 与 ResearchView 的关系
 * 本组件是弹窗形态（ResearchFab「边读边抽取」的就近入口），
 * ResearchView 是主屏全屏形态（NavRail「研究」入口）。两者渲染同一个
 * ResearchWorkbench，页签与筛选状态在形态切换间不共享（各自的组件实例），
 * 但业务数据都在 Pinia store 里，实际体验是一致的。
 *
 * # 父组件通信
 * - `open` prop：控制弹窗显示状态
 * - `@close` 事件：通知父组件关闭弹窗（生成期间的阻塞拦截在内核的 close() 里）
 */
import BaseModal from './BaseModal.vue'
import ResearchWorkbench from './ResearchWorkbench.vue'
import { useReportPeriodStore } from '@/stores/reportPeriod'
import { useToastStore } from '@/stores/toast'

const reportStore = useReportPeriodStore()
const toast = useToastStore()

// open 由模板消费（BaseModal 的 :open）；defineProps 的返回值无需接收
defineProps<{
  /** 弹窗是否打开 */
  open: boolean
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

/**
 * BaseModal 的关闭回调（Esc / 点遮罩走这里）
 *
 * 生成期间**拦下关闭**并给一次反馈（决策⑬：P0–P2 先阻塞）。内核关闭钮的
 * 同款拦截在 ResearchWorkbench 的 close() 里；BaseModal 自己的关闭路径
 * 不经过内核，所以要在这里再挡一道。
 *
 * # 这里**只发 close 意图**，不重置任何内部状态（理由见 ResearchWorkbench.close）
 */
function requestClose() {
  if (reportStore.generating) {
    toast.show('正在生成报告，请稍候')
    return
  }
  emit('close')
}
</script>
