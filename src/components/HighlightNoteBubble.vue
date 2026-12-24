<template>
  <!-- 批注气泡：点击正文里的高亮块后浮出。
       用 fixed + 由宿主传入锚点矩形定位，而不是塞进正文 DOM 里——
       正文是 v-html 的产物，任何往里插节点的做法都会在下次重绘时被冲掉。 -->
  <!-- @click.stop：气泡挂在阅读栏内部，不拦的话点按钮会冒泡到 .content 的
       "展开文章列表"上，造成一次无意义的布局抖动 -->
  <div class="hnb" :style="pos" role="dialog" aria-label="批注" @click.stop>
    <blockquote class="hnb-quote">{{ highlight.text }}</blockquote>

    <textarea
      ref="input"
      v-model="text"
      class="hnb-input"
      rows="3"
      placeholder="写一句你的判断……"
      @keydown.enter.meta.prevent="save"
      @keydown.enter.ctrl.prevent="save"
    ></textarea>

    <div class="hnb-foot">
      <span class="hnb-hint" v-if="dirty">未保存</span>
      <span class="hnb-grow"></span>
      <button class="hnb-btn is-danger" type="button" @click="emit('remove')">删除高亮</button>
      <button class="hnb-btn" type="button" @click="emit('close')">关闭</button>
      <button class="hnb-btn is-primary" type="button" :disabled="!dirty" @click="save">
        保存
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 高亮批注气泡
 *
 * # 为什么点高亮是"看"而不是"删"
 * 只有高亮、没有批注的时代，点一下就是唯一的删除入口，所以那时点它弹删除确认是合理的。
 * 现在高亮多半带着一句判断，误删一条批注的代价远大于多点一次按钮——所以删除退到气泡里。
 *
 * # 为什么定位用 fixed + 锚点矩形
 * 正文由 `v-html` 渲染、`renderHighlightMarks` 会在每次高亮变化后把 mark 拆开重包，
 * 任何插进正文 DOM 的气泡节点都会在下一次重绘时被连带清掉。用 fixed 挂在流外，
 * 由宿主给一个 `getBoundingClientRect` 的结果即可，滚动时关闭（见 ContentColumn）。
 */
import { computed, nextTick, ref, watch } from 'vue'
import type { Highlight } from '@/types'

const props = defineProps<{
  highlight: Highlight
  /** 锚点（高亮块的视口矩形）；null 时不显示 */
  anchor: DOMRect | null
}>()

const emit = defineEmits<{
  (e: 'save', note: string): void
  (e: 'remove'): void
  (e: 'close'): void
}>()

const WIDTH = 336
const input = ref<HTMLTextAreaElement | null>(null)
const text = ref(props.highlight.note)
const dirty = computed(() => text.value.trim() !== props.highlight.note.trim())

const pos = computed(() => {
  const r = props.anchor
  if (!r) return { left: '-9999px', top: '-9999px' }
  // 水平居中于高亮块，再夹到视口内（贴边的文章段落很常见）
  let left = r.left + r.width / 2 - WIDTH / 2
  left = Math.min(Math.max(12, left), window.innerWidth - WIDTH - 12)
  // 下方放不下时翻到上方：批注通常出现在长文中间，下方可能已经到底
  const height = 230
  let top = r.bottom + 8
  if (top + height > window.innerHeight) {
    top = Math.max(12, r.top - height - 8)
  }
  return { left: `${Math.round(left)}px`, top: `${Math.round(top)}px`, width: `${WIDTH}px` }
})

// 换一条高亮时同步编辑框内容（组件被复用时 props 会变）
watch(
  () => props.highlight.id,
  () => {
    text.value = props.highlight.note
    void nextTick(() => input.value?.focus())
  }
)

function save(): void {
  emit('save', text.value.trim())
}
</script>

<style scoped>
.hnb {
  position: fixed;
  z-index: 120;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-2) var(--sp-1);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  box-shadow: var(--shadow-pop);
}

/* 引文：告诉用户"你在改哪一句"，只显示三行，长了就截 */
.hnb-quote {
  margin: 0;
  padding: var(--sp-1) var(--sp-2);
  border-left: 2px solid var(--hl-yellow);
  border-radius: 0 var(--r-sm) var(--r-sm) 0;
  background: var(--surface-muted);
  font-size: var(--fs-xs);
  line-height: 1.6;
  color: var(--text-secondary);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.hnb-input {
  resize: vertical;
  min-height: 62px;
  max-height: 200px;
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  padding: var(--sp-1) var(--sp-2);
  font-family: inherit;
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-primary);
  background: var(--surface);
  outline: none;
}

.hnb-input:focus {
  border-color: var(--primary);
}

.hnb-foot {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
}

.hnb-grow {
  flex: 1;
}

.hnb-hint {
  font-size: 11px;
  color: var(--warning-text, var(--text-tertiary));
}

.hnb-btn {
  border: none;
  background: transparent;
  border-radius: var(--r-sm);
  padding: 3px 9px;
  font-family: inherit;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  cursor: pointer;
}

.hnb-btn:hover {
  background: var(--hover-bg);
  color: var(--text-primary);
}

.hnb-btn.is-primary {
  background: var(--primary-solid);
  color: var(--primary-solid-fg, #fff);
}

.hnb-btn.is-primary:disabled {
  opacity: 0.45;
  cursor: default;
}

.hnb-btn.is-danger:hover {
  color: var(--danger-text, var(--danger));
}
</style>
