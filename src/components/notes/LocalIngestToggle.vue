<template>
  <!-- 本机资料「纳入研究时间线」控制条。
       一个资料文件进不进时间线是逐篇的决定：默认全量等于把几百篇日记塞进事件库，
       时间线立刻失去信噪比。所以这里只做一件小事——让当前打开的这一篇有开关。 -->
  <div class="lit">
    <button
      class="lit-btn"
      :class="{ on: !!status }"
      type="button"
      :disabled="busy"
      :title="toggleHint"
      @click="toggle"
    >
      {{ status ? '已纳入' : '纳入研究' }}
    </button>

    <button
      v-if="status"
      class="lit-btn"
      type="button"
      :disabled="busy"
      :title="`从这篇资料里提取事件（分段跑，先预览再写入）。当前 ${status.eventCount} 条事件`"
      @click="openPreview"
    >
      抽事件
    </button>

    <!-- 源文件改过：影子文章还是旧内容。只提示，不自动重抽——静默烧配额比旧数据更糟 -->
    <button
      v-if="status?.stale"
      class="lit-btn lit-stale"
      type="button"
      :disabled="busy"
      title="源文件已修改，时间线上的内容还是旧的。点这里同步并重抽"
      @click="resync"
    >
      源已变更
    </button>

    <LocalPreviewModal
      v-if="previewOpen"
      :open="previewOpen"
      :kind="kind"
      :ref-key="refKey"
      @close="previewOpen = false"
      @committed="reload"
    />
  </div>
</template>

<script setup lang="ts">
/**
 * 本机资料纳入开关
 *
 * # 为什么放在工具条而不是列表行上
 * 纳入是「这一篇」的动作，用户判断的依据是正文内容；放在列表里等于要求
 * 在不看内容的情况下决定，只会得到两种结果：全选、或者不选。
 *
 * # 撤下为什么需要确认
 * 解绑会连影子文章与它名下的全部事件一起删掉（事件离开文章没有意义）。
 * 这条链路的代价是几十条事件，不该由一次误点决定。
 */
import { computed, onMounted, ref, watch } from 'vue'
import LocalPreviewModal from './LocalPreviewModal.vue'
import { useLocalStore, type LocalStatus } from '@/stores/local'
import { useToastStore } from '@/stores/toast'
import { showConfirm } from '@/stores/modal'

const props = defineProps<{
  /** 'note' | 'document' */
  kind: string
  /** 笔记相对路径，或文档 id 字符串 */
  refKey: string
  /** 源文件在界面上的显示名，仅用于确认文案 */
  label?: string
}>()

const local = useLocalStore()
const toast = useToastStore()

const status = ref<LocalStatus | null>(null)
const busy = ref(false)
const previewOpen = ref(false)

const toggleHint = computed(() =>
  status.value
    ? `已在这篇资料下入库 ${status.value.eventCount} 条事件。点一下撤下（删除影子文章与事件，源文件不动）`
    : '把这篇文章当成研究材料：抽取事件、进时间线、可被报告与助手检索'
)

async function reload(): Promise<void> {
  if (!props.refKey) {
    status.value = null
    return
  }
  try {
    status.value = await local.status(props.kind, props.refKey)
  } catch {
    status.value = null
  }
}

async function toggle(): Promise<void> {
  if (busy.value || !props.refKey) return
  if (!status.value) {
    busy.value = true
    try {
      status.value = await local.ingest(props.kind, props.refKey)
      toast.show('已纳入研究时间线，点「提取事件」开始抽取')
    } catch (e) {
      toast.show(e instanceof Error ? e.message : String(e))
    } finally {
      busy.value = false
    }
    return
  }

  const n = status.value.eventCount
  const ok = await showConfirm({
    title: '撤下这篇资料？',
    message:
      n > 0
        ? `会删除它在时间线上的 ${n} 条事件。源文件本身不会被删除。`
        : '会解除它与研究时间线的关联。源文件本身不会被删除。'
  })
  if (!ok) return

  busy.value = true
  try {
    await local.detach(props.kind, props.refKey)
    status.value = null
    toast.show('已撤下')
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  } finally {
    busy.value = false
  }
}

/**
 * 同步并重抽
 *
 * 刻意不自动：一次重抽是几十次模型调用，值不值得由用户决定。
 * 同步本身只是重新物化正文，代价可以忽略。
 */
async function resync(): Promise<void> {
  busy.value = true
  try {
    const s = await local.ingest(props.kind, props.refKey)
    status.value = s
    previewOpen.value = true
    toast.show('正文已同步，确认后写入新事件')
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  } finally {
    busy.value = false
  }
}

function openPreview(): void {
  previewOpen.value = true
}

onMounted(reload)
// 换一篇资料（编辑器 / 查看器都是按 key 重挂的，这里兜住同实例换稿的情况）
watch(() => [props.kind, props.refKey], reload)
</script>

<style scoped>
.lit {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: none;
}

.lit-btn {
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: transparent;
  font-size: 11px;
  color: var(--text-secondary);
  cursor: pointer;
  white-space: nowrap;
}

.lit-btn:hover:not(:disabled) {
  background: var(--hover-bg);
  color: var(--text-primary);
}

.lit-btn:disabled {
  opacity: 0.5;
  cursor: default;
}

/* 已纳入是一个「状态」，不是一次动作：给一点点底色，避免被当成可以再点一次的动作 */
.lit-btn.on {
  color: var(--text-primary);
  background: var(--hover-bg);
  border-color: transparent;
}

.lit-stale {
  color: var(--text-primary);
  border-style: dashed;
}
</style>
