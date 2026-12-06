<template>
  <!-- 资料库空间：列表 + 内容区两栏，结构上与阅读空间同构（窄栏 + 主区），
       切换空间时左边界与栏宽都不跳，用户的肌肉记忆可以复用。
       内容区二选一：选中 PDF 时是查看器，其余时候是笔记编辑器。 -->
  <div class="notes-view">
    <NoteList />
    <!-- 批注档：右栏是"这篇文章的全部批注"，与笔记编辑器互斥 -->
    <AnnotationPane
      v-if="ui.libraryTab === 'annotations'"
      @changed="onAnnotationsChanged"
    />
    <PdfViewer v-else-if="currentPdf" :key="currentPdf.id" :doc="currentPdf" @close="ds.currentId = null" />
    <NoteEditor v-else />
  </div>
</template>

<script setup lang="ts">
/**
 * 资料库空间容器
 *
 * # 为什么不做成工作台里的一个页签
 * `TitleBar.vue` 已明确记下"工作台的页签层被砍掉，别加回来"——那里再挂一层就是
 * 双层导航。资料库是"列表 + 内容区"，与阅读空间同构、与工作台（整幅仪表盘）不同构，
 * 它本来就是一个独立的空间形态。
 *
 * # 右栏为什么在两个组件之间切换、而不是叠在一起用 v-show
 * PDF 查看器持有 pdf.js 的 worker 与 canvas，笔记编辑器持有 textarea 的光标与选区；
 * 两者同时挂载既要处理焦点归属，又白占一份内存。切换时各自的卸载钩子会做清理
 * （编辑器卸载前落盘草稿），所以 v-if 是更干净的做法。
 *
 * # 加载时机
 * 列表组件挂载时自己调 `refresh(false)`（增量扫描）与 `documents.load()`。
 * 容器不代劳：笔记可能被用户在 Obsidian 里新建，每次进入都该扫一遍；
 * 把这件事放在列表里，谁渲染谁负责，不会漏。
 */
import { computed } from 'vue'
import { useDocumentsStore } from '@/stores/documents'
import { useArticlesStore } from '@/stores/articles'
import { useUiStore } from '@/stores/ui'
import NoteList from './notes/NoteList.vue'
import NoteEditor from './notes/NoteEditor.vue'
import PdfViewer from './notes/PdfViewer.vue'
import AnnotationPane from './notes/AnnotationPane.vue'

const ds = useDocumentsStore()
const articlesStore = useArticlesStore()
const ui = useUiStore()
const currentPdf = computed(() => ds.documents.find((d) => d.id === ds.currentId) ?? null)

/**
 * 批注被改/删之后重算左栏
 *
 * 左栏的"条数 / 最近时间"是聚合出来的，删掉最后一条后那篇文章不该再出现；
 * 同时若删的正是当前选中的那篇，选中态要一起清掉——否则右栏会挂着一篇
 * 已经不在列表里的文章。
 */
async function onAnnotationsChanged(): Promise<void> {
  await articlesStore.loadAnnotatedArticles()
  const stillThere = articlesStore.annotatedArticles.some(
    (a) => a.articleId === ui.annotationArticleId
  )
  if (!stillThere) ui.annotationArticleId = null
}
</script>

<style scoped>
.notes-view {
  flex: 1;
  min-width: 0;
  display: flex;
  min-height: 0;
  background: var(--bg);
}

/* 引用选择器的遮罩、划选调色板是 absolute 定位，需要一个定位上下文 */
.notes-view {
  position: relative;
}
</style>
