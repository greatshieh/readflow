<template>
  <!-- 资料库空间：列表 + 内容区两栏，结构上与阅读空间同构（窄栏 + 主区），
       切换空间时左边界与栏宽都不跳，用户的肌肉记忆可以复用。
       内容区按选中项切换：批注面板 / PDF 阅读器 / 图片查看器 / 附件卡 / 笔记编辑器。 -->
  <div class="notes-view">
    <NoteList />
    <!-- 批注档：右栏是"这篇文章的全部批注"，与笔记编辑器互斥 -->
    <AnnotationPane
      v-if="ui.libraryTab === 'annotations'"
      @changed="onAnnotationsChanged"
    />
    <PdfViewer
      v-else-if="currentDoc && currentKind === 'pdf'"
      :key="currentDoc.id"
      :doc="currentDoc"
      @close="ds.currentId = null"
    />
    <DocImageViewer
      v-else-if="currentDoc && currentKind === 'image'"
      :key="currentDoc.id"
      :doc="currentDoc"
      @close="ds.currentId = null"
    />
    <DocAttachmentView
      v-else-if="currentDoc"
      :key="currentDoc.id"
      :doc="currentDoc"
      @close="ds.currentId = null"
    />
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
 * # 右栏为什么在几个组件之间切换、而不是叠在一起用 v-show
 * PDF 查看器持有 pdf.js 的 worker 与 canvas，笔记编辑器持有 textarea 的光标与选区，
 * 图片查看器持有 blob URL；同时挂载既要处理焦点归属，又白占一份内存（一份大图
 * 或一份 PDF 能占几十 MB）。切换时各自的卸载钩子会做清理（编辑器卸载前落盘草稿、
 * 图片卸载时释放 blob URL），所以 v-if 是更干净的做法。
 *
 * # 资料为什么按扩展名分流
 * 应用内能渲染的只有 PDF 与图片；Word / Excel / PowerPoint 交给系统里的软件，
 * 右栏只给一张卡（文件名、大小、打开按钮）。判定逻辑集中在 `utils/docKind.ts`，
 * 组件这里只认三种结论，不认十几个扩展名。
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
import { docKind, type DocKind } from '@/utils/docKind'
import NoteList from './notes/NoteList.vue'
import NoteEditor from './notes/NoteEditor.vue'
import PdfViewer from './notes/PdfViewer.vue'
import DocImageViewer from './notes/DocImageViewer.vue'
import DocAttachmentView from './notes/DocAttachmentView.vue'
import AnnotationPane from './notes/AnnotationPane.vue'

const ds = useDocumentsStore()
const articlesStore = useArticlesStore()
const ui = useUiStore()
const currentDoc = computed(() => ds.documents.find((d) => d.id === ds.currentId) ?? null)

/** 当前资料的处理方式（无选中时为 null） */
const currentKind = computed<DocKind | null>(() =>
  currentDoc.value ? docKind(currentDoc.value.file_name) : null
)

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
