<template>
  <!-- 「论点」页签内的两段式分段控件：判断 / 待跟。
       语义用「切换按钮组」而不是 `role="tablist"`：真正的 tab 语义要求
       `aria-controls` 指向 panel、且用 roving tabindex + 左右方向键切换；
       这两段的 panel 由 `ThesisPanel` 自己渲染，只加 `role="tab"`
       会让读屏播报"第 1 个，共 2 个页签"却按方向键毫无反应 ——
       半套 tab 语义比不用 tab 语义更糟。与 `ReportSegmentBar` 同一取舍。

       位置：常驻在内容区**之上**（不跟着内容滚走）。两段各自有滚动容器，
       分段塞进去会变成"滚到一半才看到另一段的入口"。 -->
  <div class="seg-bar" role="group" aria-label="判断与待跟">
    <button
      v-for="opt in OPTIONS"
      :key="opt.value"
      type="button"
      class="seg-btn"
      :class="{ active: modelValue === opt.value }"
      :aria-pressed="modelValue === opt.value"
      @click="emit('update:modelValue', opt.value)"
    >
      {{ opt.label }}
    </button>
  </div>
</template>

<script setup lang="ts">
/**
 * 论点页签内的分段控件
 *
 * # 职责
 * 在「判断」与「待跟」两段之间切换。它只改 `v-model`，两段的内容由
 * `ThesisPanel` 决定怎么渲染。
 *
 * # 为什么两段而不是两个页签
 * 两者是同一件事的两个成熟度——都是"我对这家公司的看法"：
 * 待跟是还没成型的那一档，判断是已经写下一句话的那一档。
 * 拆成两个页签会让侧栏变成七项，而且用户会以为"待跟"是另一种东西。
 * 这与当初把覆盖从实体页签里拆出去不是一回事（那次的理由是配置与台账心智不同）。
 */
import type { ThesisSegment } from '@/utils/thesisJump'

defineProps<{ modelValue: ThesisSegment }>()

const emit = defineEmits<{
  'update:modelValue': [value: ThesisSegment]
}>()

/** 两段定义（顺序即展示顺序：判断在前，它是这个页签的默认落点） */
const OPTIONS: { value: ThesisSegment; label: string }[] = [
  { value: 'theses', label: '判断' },
  { value: 'watch', label: '待跟' },
]
</script>

<style scoped>
/* 与 ReportSegmentBar 的 .seg-bar 逐字一致：同一个控件在同一个工作台里
   出现两次，两处各写一份样式，改一处漏一处就会变成"看起来像两个功能"。 */
.seg-bar {
  flex-shrink: 0;
  display: flex;
  gap: 2px;
  padding: 3px;
  margin: var(--sp-3) var(--sp-5) 0;
  background: var(--fill);
  border-radius: var(--r-lg);
}
.seg-btn {
  flex: 1;
  border: none;
  background: none;
  padding: 7px 10px;
  border-radius: 7px;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-modal-label);
  font-weight: 500;
  color: var(--text-secondary);
  transition:
    background var(--m-state, 160ms) var(--m-ease-out, ease-out),
    color var(--m-state, 160ms) var(--m-ease-out, ease-out),
    box-shadow var(--m-state, 160ms) var(--m-ease-out, ease-out);
}
.seg-btn:hover {
  color: var(--text-primary);
}
.seg-btn.active {
  background: var(--surface);
  color: var(--text-primary);
  box-shadow: 0 1px 3px rgba(16, 24, 40, 0.1);
}
.seg-btn:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}
</style>
