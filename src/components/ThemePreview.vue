<template>
  <!-- 主题选择：三格缩略界面。
       为什么不用下拉 / 分段控件：主题是"外观"，选之前应该先看到长什么样。
       文字标签「浅色 / 深色 / 跟随系统」表达不了"跟随系统 = 两半"这层语义，
       而缩略图可以——第三格的左右分色就是它相对于前两格的全部信息。 -->
  <div class="theme-row" role="radiogroup" aria-label="主题">
    <button
      v-for="opt in OPTIONS"
      :key="opt.value"
      type="button"
      class="theme-card"
      :class="{ active: opt.value === modelValue }"
      :data-mode="opt.value"
      role="radio"
      :aria-checked="opt.value === modelValue"
      :aria-label="opt.label"
      :title="opt.label"
      @click="pick(opt.value)"
    >
      <span class="tc-fill"></span>
      <span class="tc-side"></span>
      <span class="tc-line l1"></span>
      <span class="tc-line l2"></span>
    </button>
  </div>
</template>

<script setup lang="ts">
/**
 * 主题预览选择器（ThemePreview）
 *
 * # 职责
 * 用三格缩略界面表达 light / dark / system 三个主题选项，替代原先进阶设置里的
 * 「主题」下拉。外框、选中描边、缩略界面的几何全部由全局类
 * `.theme-card` / `.tc-*` 提供（styles.css 设置面板一节），本组件只负责
 * 每种主题的配色与交互。
 *
 * # 为什么不复用 SegmentedControl
 * 分段控件传达的是"三个等价的小选项"，而主题有明确的空间感（浅 / 暗 / 两半），
 * 缩略图能在同一视觉语法里表达这层差异；换成三段文字则需要用户在脑中翻译一次。
 *
 * # Props / Emits
 * - `modelValue`：当前主题值（light / dark / system）
 * - `update:modelValue`：支持 v-model
 */

/** 三个主题选项（顺序固定：浅 → 深 → 跟随系统，由具体到抽象） */
const OPTIONS = [
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' },
  { value: 'system', label: '跟随系统' },
] as const

const props = defineProps<{ modelValue: string }>()

const emit = defineEmits<{
  (e: 'update:modelValue', value: string): void
}>()

/**
 * 选中主题
 *
 * @param value - 被点击的主题值
 * @returns 无返回值；值变化时抛 update:modelValue
 */
function pick(value: string): void {
  if (value === props.modelValue) return
  emit('update:modelValue', value)
}
</script>

<style scoped>
/* 缩略界面三块：整片底 / 左窄条侧栏 / 两条文字线。
   配色写死而不读主题变量——这三格要同时呈现"三种外观"，
   若跟着当前主题走，深色那格在浅色主题下就画不出来了。 */
.tc-fill { position: absolute; inset: 0; }

/* 浅色：纸白底 + 暖灰侧栏。侧栏与文字线的对比要够——52×36 的小格里，
   1.3:1 的对比在屏幕上直接读成"一块空白"，三格就退化成三个方块 */
.theme-card[data-mode='light'] .tc-fill { background: #f7f6f3; }
.theme-card[data-mode='light'] .tc-side { background: #e4ded1; }
.theme-card[data-mode='light'] .tc-line { background: #a9a196; }

/* 深色：近黑底 + 更深侧栏，文字线提亮到能读出"有字"的程度 */
.theme-card[data-mode='dark'] .tc-fill { background: #24262c; }
.theme-card[data-mode='dark'] .tc-side { background: #131418; }
.theme-card[data-mode='dark'] .tc-line { background: #5f6370; }

/* 跟随系统：左半浅、右半深，侧栏与文字线取中间灰 —— 两边压上去都不至于消失。
   中缝补 1px 细线：没有它时两半的明度差在 13px 宽的侧栏上会被读成"渐变"，
   加了才读作"两套外观并置"。 */
.theme-card[data-mode='system'] .tc-fill {
  background: linear-gradient(90deg, #f7f6f3 0 50%, #24262c 50% 100%);
}
.theme-card[data-mode='system'] .tc-fill::after {
  content: '';
  position: absolute;
  left: 50%;
  top: 0;
  bottom: 0;
  width: 1px;
  background: rgba(128, 128, 138, 0.5);
}
.theme-card[data-mode='system'] .tc-side { background: rgba(122, 124, 134, 0.5); }
.theme-card[data-mode='system'] .tc-line { background: rgba(122, 124, 134, 0.72); }
</style>
