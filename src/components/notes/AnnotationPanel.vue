<template>
  <aside class="ap" aria-label="高亮批注">
    <div class="ap-head">
      <span>批注（{{ annotations.length }}）</span>
      <span class="ap-hint">{{ hint }}</span>
    </div>
    <div class="ap-list">
      <div
        v-for="ann in annotations"
        :key="ann.id"
        class="ap-item"
        :class="{ active: activeId === ann.id, lost: lostIds.has(ann.id) }"
        @click="clickAnn(ann)"
      >
        <div class="ap-item-head">
          <span class="ap-dot" :style="{ background: highlightSwatch(ann.color) }"></span>
          <span class="ap-where">
            <template v-if="lostIds.has(ann.id)">
              <span class="ap-lost">原文已改动，未定位</span>
            </template>
            <template v-else>{{ where(ann) }}</template>
          </span>
          <button
            class="ap-del"
            type="button"
            title="删除高亮"
            @click.stop="emit('remove', ann)"
          >
            <IconTrash2 class="ap-del-icon" />
          </button>
        </div>
        <div class="ap-text" :title="ann.text">{{ ann.text }}</div>

        <template v-if="activeId === ann.id">
          <textarea
            v-model="noteDraft"
            class="ap-note-input"
            rows="3"
            placeholder="写批注（可空）"
            @click.stop
          ></textarea>
          <div class="ap-actions">
            <button class="ap-save" type="button" @click.stop="saveNote">保存批注</button>
            <button class="ap-cancel" type="button" @click.stop="emit('update:activeId', null)">收起</button>
          </div>
        </template>
        <div v-else-if="ann.note" class="ap-note">{{ ann.note }}</div>
      </div>
      <div v-if="!annotations.length" class="ap-empty">{{ empty }}</div>
    </div>
  </aside>
</template>

<script setup lang="ts">
/**
 * 批注侧栏：高亮列表、跳转、补批注文字、删除
 *
 * PDF 查看器与笔记编辑器共用。两者只差两处：一条批注"在哪"的说法（第几页 /
 * 不显示）与空态文案，所以由宿主传入；其余交互（点条目跳到正文、就地写批注、
 * 悬停出删除钮）完全一致——用户在两种资料之间切换不该重新学一遍。
 *
 * 职责边界：哪条展开由宿主持有（`activeId`，双向绑定）——正文里的高亮块被点击
 * 时宿主也要能展开对应条目，状态放在宿主手里两处才同步。这里只管批注草稿与
 * "保存批注文字"这一个动作；删除要确认、点击要滚到正文，都交还给宿主
 * （`remove` / `locate`）。
 */
import { ref, watch } from 'vue'
import { useDocumentsStore, type DocAnnotation } from '@/stores/documents'
import { highlightSwatch } from '@/composables/useHighlights'
import IconTrash2 from '~icons/lucide/trash-2'

const props = withDefaults(
  defineProps<{
    annotations: DocAnnotation[]
    /** 当前展开的批注 id（null = 都收起） */
    activeId: number | null
    /** 定位失效的批注 id（原文被改，那句话找不到了） */
    lostIds?: Set<number>
    /** 标题右侧的操作提示 */
    hint: string
    /** 一条批注的位置说明 */
    where?: (ann: DocAnnotation) => string
    /** 没有批注时的引导 */
    empty: string
  }>(),
  { lostIds: () => new Set<number>(), where: () => '' },
)

/** `locate`：用户点了某条，宿主据此把正文滚过去 */
const emit = defineEmits<{
  (e: 'update:activeId', id: number | null): void
  (e: 'locate', id: number): void
  (e: 'remove', ann: DocAnnotation): void
}>()

const store = useDocumentsStore()

const noteDraft = ref('')

/** 换一条展开时，草稿从那条已有的批注起 */
watch(
  () => props.activeId,
  (id) => {
    noteDraft.value = props.annotations.find((a) => a.id === id)?.note ?? ''
  },
  { immediate: true },
)

function clickAnn(ann: DocAnnotation): void {
  if (props.activeId === ann.id) {
    emit('update:activeId', null)
    return
  }
  emit('update:activeId', ann.id)
  emit('locate', ann.id)
}

async function saveNote(): Promise<void> {
  if (props.activeId === null) return
  await store.updateAnnotationNote(props.activeId, noteDraft.value.trim())
  emit('update:activeId', null)
}

// 被删除的批注若正展开着，列表里已没有它，展开态要跟着收掉
watch(
  () => props.annotations.some((a) => a.id === props.activeId),
  (present) => {
    if (!present) emit('update:activeId', null)
  },
)
</script>

<style scoped>
.ap {
  width: 300px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  border-left: 1px solid var(--shell-hair);
  background: var(--shell-bg);
  min-height: 0;
}

.ap-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  padding: 10px 12px;
  font-size: 12px;
  font-weight: 500;
  color: var(--text-primary);
  border-bottom: 1px solid var(--shell-hair);
}

.ap-hint {
  font-size: 11px;
  font-weight: 400;
  color: var(--text-tertiary);
}

.ap-list {
  flex: 1;
  overflow-y: auto;
  padding: 8px;
}

.ap-item {
  padding: 8px 10px;
  border-radius: var(--r-md, 8px);
  cursor: pointer;
  transition: background 0.15s ease-out;
}

.ap-item:hover {
  background: var(--fill);
}

.ap-item.active {
  background: var(--primary-tint);
}

.ap-item-head {
  display: flex;
  align-items: center;
  gap: 6px;
}

.ap-dot {
  width: 10px;
  height: 10px;
  border-radius: 3px;
  flex-shrink: 0;
}

.ap-where {
  flex: 1;
  font-size: 11px;
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 定位失效（原文被改）的标签：给出状态而不是让用户猜为什么点不动 */
.ap-lost {
  color: var(--danger-text, #c0392b);
}

.ap-del {
  display: none;
  border: none;
  background: none;
  cursor: pointer;
  color: var(--text-tertiary);
  padding: 2px;
  border-radius: 4px;
}

.ap-item:hover .ap-del {
  display: inline-flex;
}

.ap-del:hover {
  color: var(--danger-text, #c0392b);
}

.ap-del-icon {
  width: 14px;
  height: 14px;
}

.ap-text {
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-primary);
  line-height: 1.5;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.ap-note {
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.5;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.ap-note-input {
  margin-top: 6px;
  width: 100%;
  box-sizing: border-box;
  border: 1px solid var(--shell-hair);
  border-radius: 6px;
  background: var(--bg-secondary, var(--shell-bg));
  color: var(--text-primary);
  font-size: 12px;
  font-family: inherit;
  padding: 6px 8px;
  resize: vertical;
}

.ap-actions {
  display: flex;
  gap: 8px;
  margin-top: 6px;
}

.ap-save,
.ap-cancel {
  padding: 4px 10px;
  border-radius: 6px;
  border: none;
  cursor: pointer;
  font-size: 12px;
  font-family: inherit;
}

.ap-save {
  background: var(--primary);
  color: var(--primary-text);
}

.ap-cancel {
  background: none;
  color: var(--text-secondary);
}

.ap-empty {
  padding: 20px 12px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-tertiary);
}
</style>
