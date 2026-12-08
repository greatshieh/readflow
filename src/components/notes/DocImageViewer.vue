<template>
  <div class="imgv">
    <header class="imgv-toolbar">
      <button class="imgv-tb-btn" type="button" title="返回资料库" @click="emit('close')">
        <IconChevronLeft class="imgv-tb-icon" />
      </button>
      <div class="imgv-title" :title="doc.file_name">{{ doc.title }}</div>
      <span class="imgv-meta">{{ docTag(doc.file_name) }} · {{ formatBytes(doc.size) }}</span>
      <button
        v-if="!error"
        class="imgv-tb-btn"
        type="button"
        :title="fit ? '按原始尺寸显示' : '适应窗口宽度'"
        :disabled="!url"
        @click="fit = !fit"
      >
        <IconMaximize2 v-if="fit" class="imgv-tb-icon" />
        <IconMinimize2 v-else class="imgv-tb-icon" />
      </button>
      <button
        class="imgv-tb-btn"
        type="button"
        title="用系统里默认的看图软件打开"
        @click="ds.openExternally(doc)"
      >
        <IconExternalLink class="imgv-tb-icon" />
      </button>
    </header>

    <div class="imgv-body">
      <p v-if="error" class="imgv-msg">{{ error }}</p>
      <p v-else-if="!url" class="imgv-msg">正在读取图片…</p>
      <img
        v-else
        class="imgv-img"
        :class="{ fit }"
        :src="url"
        :alt="doc.title"
      />
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 图片资料的查看器
 *
 * # 为什么转 blob URL 而不是给 <img> 一个 file:// 地址
 * WebView 里 `file://` 会被 CSP 与 Tauri 的协议白名单挡住，直接写路径拿不到图。
 * 走已有的 `documents_read_bytes` 拿字节、在内存里拼一个 blob，格式（MIME）
 * 按扩展名给——字节里没有可靠的类型信息，而 `<img>` 需要它。
 *
 * # 为什么组件卸载时一定要 revoke
 * blob URL 会把整份图片钉在内存里直到释放或页面关闭。一份 20 MB 的扫描图
 * 连着翻几次，任务管理器上的数字会让人以为应用漏内存。这不只是"优雅"的问题。
 *
 * # 为什么只做两档缩放
 * 看资料的需要只有两种：整张看全（适应窗口）和看清细节（原始尺寸 1:1）。
 * 中间那些比例对着 PDF 那套缩放控件才有意义——图片没有分页，连续缩放只是
 * 让"我到底在看哪儿"变得更难。
 */
import { onBeforeUnmount, ref, watch } from 'vue'
import { useDocumentsStore, type DocumentMeta } from '@/stores/documents'
import { docTag, formatBytes, imageMime } from '@/utils/docKind'
import IconChevronLeft from '~icons/lucide/chevron-left'
import IconMaximize2 from '~icons/lucide/maximize-2'
import IconMinimize2 from '~icons/lucide/minimize-2'
import IconExternalLink from '~icons/lucide/external-link'

const props = defineProps<{ doc: DocumentMeta }>()
const emit = defineEmits<{ close: [] }>()

const ds = useDocumentsStore()

/** 图片的 blob URL（空串 = 还没读到） */
const url = ref('')
/** 读取失败的原因 */
const error = ref('')
/** 适应窗口宽度（false = 原始尺寸 1:1） */
const fit = ref(true)

function revoke(): void {
  if (url.value) {
    URL.revokeObjectURL(url.value)
    url.value = ''
  }
}

async function loadImage(): Promise<void> {
  revoke()
  error.value = ''
  try {
    const buf = await ds.readBytes(props.doc)
    if (buf.byteLength === 0) {
      error.value = '这份图片的副本是空的，可能已被清理'
      return
    }
    url.value = URL.createObjectURL(new Blob([buf], { type: imageMime(props.doc.file_name) }))
  } catch (e) {
    error.value = String(e)
  }
}

// 同一份组件实例可能被换 doc 复用（v-if 的 key 挡掉了绝大多数情况，
// 但 key 变化时组件是新实例，这里只是兜底）
watch(() => props.doc.id, loadImage, { immediate: true })

onBeforeUnmount(revoke)
</script>

<style scoped>
.imgv {
  flex: 1;
  min-width: 0;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.imgv-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--shell-hair);
  background: var(--shell-bg);
  flex-shrink: 0;
}

.imgv-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--text-primary);
}

.imgv-meta {
  font-size: 12px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

.imgv-tb-btn {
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

.imgv-tb-btn:hover:not(:disabled) {
  background: var(--fill);
  color: var(--text-primary);
}

.imgv-tb-btn:disabled {
  opacity: 0.4;
  cursor: default;
}

.imgv-tb-icon {
  width: 16px;
  height: 16px;
}

/* 棋盘底：透明 PNG 在白底上看不出边界，灰底加一点对比才像"一张图" */
.imgv-body {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 16px;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  background: var(--bg);
}

.imgv-img {
  display: block;
  max-width: none;
  /* 原始尺寸：按自身像素展开，超出就滚动 */
  border-radius: var(--r-sm);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
}

/* 适应窗口：宽度锁在容器内，高度不超一屏 */
.imgv-img.fit {
  max-width: 100%;
  max-height: calc(100vh - 96px);
  width: auto;
  height: auto;
  object-fit: contain;
}

.imgv-msg {
  margin: auto;
  font-size: var(--fs-sm);
  color: var(--text-secondary);
}
</style>
