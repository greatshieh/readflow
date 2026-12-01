<template>
  <!-- 分段控件：3~4 个互斥选项平铺。

       为什么不用 AppSelect：下拉需要两次点击（先展开才看得到有哪些选项），
       而 3~4 个短标签全部平铺只占 120~180px。选项数量决定控件形态——
       超过 5 个才值得收起，少于等于 4 个一律平铺。

       为什么不用原生 radio：外观要与设置面板的胶囊体系一致，且这里需要
       "选中态是一块浮起的白片"这种视觉，原生 radio 只能画一个圆点。 -->
  <div class="seg" role="radiogroup" :aria-label="label">
    <button
      v-for="opt in options"
      :key="String(opt.value)"
      type="button"
      class="seg-item"
      :class="{ active: opt.value === modelValue }"
      role="radio"
      :aria-checked="opt.value === modelValue"
      :disabled="disabled"
      @click="pick(opt.value)"
    >
      {{ opt.label }}
    </button>
  </div>
</template>

<script setup lang="ts">
/**
 * 分段控件（SegmentedControl）
 *
 * # 职责
 * 为 3~4 个互斥枚举值提供「全部可见 + 一次点击」的选择控件，替代原先设置面板里
 * 字号档位、主题这类小集合也走下拉的做法。
 *
 * # 为什么是受控组件
 * 真值在 settings 表里（由 setSetting 落库）。组件不持有状态，只在点击时抛出
 * 新值，由父组件决定何时写库、失败时如何回滚——与 AppSwitch 保持同一套约定。
 *
 * # Props
 * - `modelValue` 当前值
 * - `options` 选项表（值 + 显示文案）
 * - `label` 无障碍组名（读屏播报"XX，单选组"）
 * - `disabled` 禁用态，用于"任务类型创建后不可改"这类场景
 *
 * # Emits
 * - `update:modelValue` 支持 v-model
 */

interface SegOption {
  /** 选项值（字符串，与 settings 表内字面量一致） */
  value: string
  /** 选项显示文案（2~3 个汉字最佳，过长会撑破分段宽度） */
  label: string
}

const props = withDefaults(
  defineProps<{
    /** 当前选中值 */
    modelValue: string
    /** 选项表 */
    options: SegOption[]
    /** 无障碍组名 */
    label: string
    /** 是否禁用 */
    disabled?: boolean
  }>(),
  { disabled: false }
)

const emit = defineEmits<{
  (e: 'update:modelValue', value: string): void
}>()

/**
 * 选中某个选项
 *
 * 点击当前已选项不重复抛值：设置项写入是一次落库，重复写同一个值只会
 * 多一次 IPC，且在"写入中"状态条上闪一下，看起来像出了什么事。
 *
 * @param value - 被点击选项的值
 * @returns 无返回值；值变化时向父组件抛 update:modelValue
 */
function pick(value: string): void {
  if (props.disabled || value === props.modelValue) return
  emit('update:modelValue', value)
}
</script>
