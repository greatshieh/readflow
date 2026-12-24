<template>
  <div class="dav">
    <header class="dav-toolbar">
      <button class="dav-tb-btn" type="button" title="返回资料库" @click="emit('close')">
        <IconChevronLeft class="dav-tb-icon" />
      </button>
      <div class="dav-title" :title="doc.file_name">{{ doc.title }}</div>
      <span class="dav-meta">{{ docTag(doc.file_name) }} · {{ formatBytes(doc.size) }}</span>
      <button class="dav-tb-btn" type="button" title="用系统里默认的软件打开" @click="open">
        <IconExternalLink class="dav-tb-icon" />
      </button>
    </header>

    <div class="dav-body">
      <div class="dav-card">
        <component :is="fileIcon" class="dav-card-icon" />
        <p class="dav-card-t">{{ doc.title }}</p>
        <p class="dav-card-x">
          <span>{{ docTag(doc.file_name) }}</span>
          <span class="dav-dot" aria-hidden="true"></span>
          <span>{{ formatBytes(doc.size) }}</span>
          <span class="dav-dot" aria-hidden="true"></span>
          <span>{{ formatAgoUtc(doc.created_at) }}导入</span>
        </p>
        <button class="btn btn-primary dav-open" type="button" @click="open">
          用系统里的软件打开
        </button>
        <p class="dav-hint">
          应用不解析这类文件的排版与公式，所以不在这里渲染——打开后由你电脑上装了的那款
          软件显示。这份副本由应用保管，原文件删掉也不影响。
        </p>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 应用内不渲染的资料：Word / Excel / PowerPoint / CSV
 *
 * # 为什么不做应用内预览
 * 这几种格式本质是压缩包里的 XML，要么引一个完整的排版引擎（不可能自己写），
 * 要么抽纯文本——而纯文本会把表格、图表、分栏、页眉页脚全压成一段顺序文本，
 * 看着像原文、实际已经不是那份文件了。投研场景里读错一个表格的列对齐，
 * 比读不到更危险。所以这里只做一件事：把文件交给专业软件。
 *
 * # 为什么点开的是副本而不是原文件
 * 用户可能已经把源文件挪走、改名或删了。副本是应用内唯一可靠的地址。
 *
 * # 这张卡为什么这么素
 * 它不是内容，只是"这份东西在这里"的说明。中间放一张假预览图（比如灰色页面
 * 缩略图）反而会让人以为点开能在应用里读。
 */
import { computed } from 'vue'
import { useDocumentsStore, type DocumentMeta } from '@/stores/documents'
import { docExt, docTag, formatBytes } from '@/utils/docKind'
import { formatAgoUtc } from '@/utils/format'
import IconChevronLeft from '~icons/lucide/chevron-left'
import IconExternalLink from '~icons/lucide/external-link'
import IconFileText from '~icons/lucide/file-text'
import IconFileSpreadsheet from '~icons/lucide/file-spreadsheet'
import IconPresentation from '~icons/lucide/presentation'
import IconFile from '~icons/lucide/file'

const props = defineProps<{ doc: DocumentMeta }>()
const emit = defineEmits<{ close: [] }>()

const ds = useDocumentsStore()

/** 按格式族给一个图标：文字 / 表格 / 演示 / 其他 */
const fileIcon = computed(() => {
  const ext = docExt(props.doc.file_name)
  if (ext === 'xls' || ext === 'xlsx' || ext === 'csv') return IconFileSpreadsheet
  if (ext === 'ppt' || ext === 'pptx') return IconPresentation
  if (ext === 'doc' || ext === 'docx') return IconFileText
  return IconFile
})

/** 交给系统软件打开（失败由 store 弹提示，这里不重复报错） */
function open(): void {
  void ds.openExternally(props.doc)
}
</script>

<style scoped>
.dav {
  flex: 1;
  min-width: 0;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.dav-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--shell-hair);
  background: var(--shell-bg);
  flex-shrink: 0;
}

.dav-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--text-primary);
}

.dav-meta {
  font-size: 12px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

.dav-tb-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  cursor: pointer;
  color: var(--text-secondary);
  border-radius: var(--r-md, 8px);
  padding: 4px;
}

.dav-tb-btn:hover {
  background: var(--fill);
  color: var(--text-primary);
}

.dav-tb-icon {
  width: 16px;
  height: 16px;
}

.dav-body {
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: var(--bg);
}

/* 卡片宽度用 max-width 而不是固定值：窄窗口下要能自己收，别把按钮挤到卡外 */
.dav-card {
  width: 100%;
  max-width: 420px;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  padding: 28px 24px;
  border: 1px solid var(--border);
  border-radius: var(--r-md, 8px);
  background: var(--surface);
}

.dav-card-icon {
  width: 40px;
  height: 40px;
  color: var(--text-tertiary);
  margin-bottom: 12px;
}

.dav-card-t {
  margin: 0 0 6px;
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--text-primary);
  word-break: break-all;
}

.dav-card-x {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 20px;
  font-size: 11px;
  color: var(--text-tertiary);
}

.dav-dot {
  width: 2px;
  height: 2px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.6;
}

.dav-open {
  width: 100%;
}

.dav-hint {
  margin: 14px 0 0;
  font-size: 11px;
  line-height: 1.6;
  color: var(--text-tertiary);
}
</style>
