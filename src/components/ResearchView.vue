<template>
  <!-- 研究工作台主屏形态：NavRail「研究」入口对应的全屏视图。
       与 ResearchModal（弹窗形态）共用 ResearchWorkbench 内核，
       本文件只提供主屏容器——没有关闭钮，退出靠 NavRail 切换或全局 Esc。 -->
  <div class="research-view">
    <ResearchWorkbench :active="true" :closable="false" @close="onClose" />
  </div>
</template>

<script setup lang="ts">
/**
 * 研究工作台全屏视图
 *
 * # 职责
 * 把共用内核 {@link ResearchWorkbench} 装进主屏：`.app-body` 在 research 视图下
 * 隐藏订阅栏（见 styles.css 的 `.main-workbench` 规则），本组件占满剩余空间。
 *
 * # close 事件的语义
 * 内核在「论点打开原文」「去复盘」等场景发 close——在全屏宿主里它意味着
 * "我要去阅读区了"，所以落回文章视图而非留在原地。
 *
 * # 状态持久
 * 工作台的所有业务状态都在 Pinia store（research / reportPeriod / theses 等），
 * 切走再切回来，页签停留处与筛选参数不丢。
 */
import { useUiStore } from '@/stores/ui'
import ResearchWorkbench from './ResearchWorkbench.vue'

const uiStore = useUiStore()

/** 内核请求离开（打开原文 / 去复盘）：落回文章阅读视图 */
function onClose() {
  uiStore.setMainView('articles')
}
</script>

<style scoped>
.research-view {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  background: var(--shell-bg);
}
</style>
