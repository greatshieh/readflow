<template>
  <!-- 分段抽取预览。
       这份弹窗存在的唯一理由：分段抽取一次能抽出上百条历史事实，直接入库会把
       当日新闻淹掉。用户在这里做的是「要不要把这些写进时间线」的决定，所以
       跑了多少段、丢了多少段、失败几段、合并掉多少条必须一并摆出来——
       任何一项被藏起来，这个决定就是在信息不全的情况下做的。 -->
  <BaseModal :open="open" title="提取事件" size="lg" @close="emit('close')">
    <div class="lp-head">
      <span class="lp-title">提取事件</span>
      <button class="lp-close" type="button" aria-label="关闭" @click="emit('close')">×</button>
    </div>

    <div v-if="loading" class="lp-loading">
      <p class="lp-loading-t">正在分段提取…</p>
      <p class="lp-loading-d">
        串行跑，每段约 20–40 秒；一份长文档可能要几分钟。中途关掉不会写任何数据。
      </p>
    </div>

    <div v-else-if="error" class="lp-error">{{ error }}</div>

    <template v-else-if="preview">
      <div class="lp-stats">
        <span v-if="preview.pageBounded">
          共 {{ preview.totalPages }} 页，命中 {{ preview.matchedPages }} 页
        </span>
        <span v-else>这份资料没有页边界，按固定长度切段</span>
        <span>跑了 {{ preview.windows }} 段</span>
        <span>抽到 {{ preview.rawEvents }} 条</span>
        <span v-if="preview.mergedDuplicates > 0">合并重复 {{ preview.mergedDuplicates }} 条</span>
        <span v-if="preview.failedWindows > 0" class="lp-bad">
          {{ preview.failedWindows }} 段失败
        </span>
      </div>

      <!-- 被丢弃的段必须说出来：不说，用户会以为全文都抽过了 -->
      <p v-if="preview.droppedSegments > 0" class="lp-warn">
        还有 {{ preview.droppedSegments }} 段因单次上限没有抽取。要抽全的话，先拆成小一些的文件。
      </p>
      <p v-if="preview.emptyWindows.length > 0" class="lp-note">
        这些段没抽到内容：{{ preview.emptyWindows.join('、') }}
      </p>

      <p v-if="preview.events.length === 0" class="lp-empty">
        一段也没抽出事件。可能是这份资料讲的东西和你的实体清单搭不上，也可能是正文不是文字（扫描件）。
      </p>

      <template v-else>
        <div class="lp-actions">
          <button class="btn btn-sm" type="button" @click="toggleAll">
            {{ allChecked ? '全不选' : '全选' }}
          </button>
          <span class="lp-count">已选 {{ selected.size }} / {{ preview.events.length }} 条</span>
        </div>

        <div class="lp-list">
          <div v-for="group in groups" :key="group.type" class="lp-group">
            <div class="lp-group-head">
              <span class="lp-group-t">{{ eventTypesStore.labelOf(group.type) }}</span>
              <span class="lp-group-n">{{ group.items.length }} 条</span>
            </div>
            <label v-for="ev in group.items" :key="ev.index" class="lp-item">
              <input
                type="checkbox"
                :checked="selected.has(ev.index - 1)"
                @change="toggle(ev.index - 1)"
              />
              <span class="lp-item-main">
                <span class="lp-item-fact">{{ ev.fact }}</span>
                <span class="lp-item-meta">
                  {{ ev.canonicalName }} · {{ ev.eventDate || '日期未给' }}
                  <template v-if="ev.pages"> · {{ ev.pages }}</template>
                  <template v-if="ev.merged > 0"> · 合并 {{ ev.merged }} 条重复</template>
                </span>
                <span v-if="ev.evidence" class="lp-item-ev">{{ ev.evidence }}</span>
              </span>
            </label>
          </div>
        </div>
      </template>
    </template>

    <div class="lp-foot">
      <button class="btn" type="button" @click="emit('close')">取消</button>
      <button
        v-if="preview && preview.events.length > 0"
        class="btn btn-primary"
        type="button"
        :disabled="committing || selected.size === 0"
        @click="submit"
      >
        {{ committing ? '写入中…' : `写入 ${selected.size} 条` }}
      </button>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 从本机资料分段抽取事件，预览后确认入库
 *
 * # 为什么预览要按事件类型分组
 * 一份招股书抽出来的内容九成是「财务」与「资本动作」，混在一个长列表里看不出
 * 结构；分组后用户能一眼判断"这次抽到的东西对不对路"，再决定全选还是逐条挑。
 *
 * # 为什么默认全选
 * 抽出来的每一条都已经过了实体校验与去重，默认不选就等于要用户逐条点几十下。
 * 真正需要挑的是长文档的少数情况——那时"全不选"比"全选"更省力，两个按钮都在。
 */
import { computed, ref, watch } from 'vue'
import BaseModal from '@/components/BaseModal.vue'
import { useLocalStore, type LocalPreview, type PreviewEvent } from '@/stores/local'
import { useEventTypesStore } from '@/stores/eventTypes'
import { useToastStore } from '@/stores/toast'

const props = defineProps<{
  open: boolean
  /** 'note' | 'document' */
  kind: string
  /** 笔记相对路径，或文档 id 字符串 */
  refKey: string
}>()

const emit = defineEmits<{ (e: 'close'): void; (e: 'committed', count: number): void }>()

const local = useLocalStore()
const eventTypesStore = useEventTypesStore()
const toast = useToastStore()

const loading = ref(false)
const committing = ref(false)
const error = ref('')
const preview = ref<LocalPreview | null>(null)
/** 勾选的事件下标（从 0 起，与后端 `keep` 一致） */
const selected = ref(new Set<number>())

const allChecked = computed(
  () => !!preview.value && selected.value.size === preview.value.events.length
)

/** 按事件类型分组，组序按首次出现顺序（与抽取结果同序，不另排） */
const groups = computed<{ type: string; items: PreviewEvent[] }[]>(() => {
  const map = new Map<string, PreviewEvent[]>()
  for (const ev of preview.value?.events ?? []) {
    const list = map.get(ev.eventType)
    if (list) list.push(ev)
    else map.set(ev.eventType, [ev])
  }
  return [...map.entries()].map(([type, items]) => ({ type, items }))
})

function toggle(idx: number): void {
  const next = new Set(selected.value)
  if (next.has(idx)) next.delete(idx)
  else next.add(idx)
  selected.value = next
}

function toggleAll(): void {
  if (!preview.value) return
  selected.value = allChecked.value
    ? new Set()
    : new Set(preview.value.events.map((e) => e.index - 1))
}

async function run(): Promise<void> {
  loading.value = true
  error.value = ''
  preview.value = null
  try {
    const res = await local.preview(props.kind, props.refKey)
    preview.value = res
    selected.value = new Set(res.events.map((e) => e.index - 1))
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    loading.value = false
  }
}

async function submit(): Promise<void> {
  if (!preview.value || committing.value) return
  committing.value = true
  try {
    const count = await local.commit(preview.value.token, [...selected.value])
    toast.show(`已写入 ${count} 条事件`)
    emit('committed', count)
    emit('close')
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  } finally {
    committing.value = false
  }
}

// 每次打开重新跑一遍：预览是"这一次抽取的结果"，不是缓存
watch(
  () => props.open,
  (open) => {
    if (open && props.refKey) run()
  },
  { immediate: true }
)
</script>

<style scoped>
.lp-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--sp-35) var(--sp-4);
  border-bottom: 1px solid var(--border);
}

.lp-title {
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}

.lp-close {
  border: none;
  background: none;
  cursor: pointer;
  font-size: var(--fs-xl);
  line-height: 1;
  min-width: 32px;
  min-height: 32px;
  display: grid;
  place-items: center;
  margin: -8px -8px -8px 0;
  color: var(--text-tertiary);
}

.lp-close:hover {
  color: var(--text-primary);
}

/* 外壳只提供遮罩与面板，内边距与分段由业务弹窗自己给 */
.lp-loading {
  padding: 32px var(--sp-4);
  text-align: center;
}

.lp-loading-t {
  margin: 0 0 8px;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}

.lp-loading-d {
  margin: 0 auto;
  max-width: 420px;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-tertiary);
}

.lp-error {
  margin: 16px var(--sp-4);
  padding: 10px 12px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-primary);
  background: var(--hover-bg);
}

.lp-stats {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  padding: 12px var(--sp-4) 10px;
  font-size: 11px;
  color: var(--text-tertiary);
}

.lp-bad {
  color: var(--text-primary);
  font-weight: 600;
}

.lp-warn {
  margin: 0 var(--sp-4) 10px;
  padding: 8px 10px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-primary);
  background: var(--hover-bg);
}

.lp-note {
  margin: 0 var(--sp-4) 10px;
  font-size: 11px;
  line-height: 1.6;
  color: var(--text-tertiary);
}

.lp-empty {
  margin: 24px var(--sp-4);
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-secondary);
}

.lp-actions {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px var(--sp-4) 8px;
  border-bottom: 1px solid var(--border);
}

.lp-count {
  font-size: 11px;
  color: var(--text-tertiary);
}

.lp-list {
  max-height: 46vh;
  overflow-y: auto;
  padding: 4px var(--sp-4) 8px;
}

.lp-group + .lp-group {
  margin-top: 10px;
}

.lp-group-head {
  display: flex;
  align-items: baseline;
  gap: 8px;
  padding: 6px 0 4px;
}

.lp-group-t {
  font-size: 11px;
  font-weight: 600;
  color: var(--text-secondary);
}

.lp-group-n {
  font-size: 10px;
  color: var(--text-tertiary);
}

.lp-item {
  display: flex;
  gap: 8px;
  padding: 7px 8px;
  border-radius: 8px;
  cursor: pointer;
}

.lp-item:hover {
  background: var(--hover-bg);
}

.lp-item input {
  margin-top: 2px;
  flex: none;
}

.lp-item-main {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.lp-item-fact {
  font-size: 12px;
  line-height: 1.55;
  color: var(--text-primary);
}

.lp-item-meta {
  font-size: 11px;
  color: var(--text-tertiary);
}

.lp-item-ev {
  font-size: 11px;
  line-height: 1.55;
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}

.lp-foot {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  padding: var(--sp-35) var(--sp-4);
  border-top: 1px solid var(--border);
}
</style>
