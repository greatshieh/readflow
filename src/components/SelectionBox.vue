<template>
  <!-- 多选勾选框：受控组件。
       用 <button> 而非 <input type="checkbox">：原生 checkbox 的外观在各平台上
       由系统绘制，与应用的 Token 体系无法对齐（此前过滤规则页就吃过这个亏，
       见 AppSwitch 的注释）。role="checkbox" + aria-checked 保留读屏语义，
       mixed 态则对应"部分选中"的全选按钮。 -->
  <button
    type="button"
    class="sel-box"
    :class="{ checked, mixed: indeterminate && !checked }"
    role="checkbox"
    :aria-checked="indeterminate && !checked ? 'mixed' : checked"
    :aria-label="label"
    :disabled="disabled"
    @click.stop="toggle"
  >
    <!-- 勾：选中态。折线坐标按 16px 视框手调，笔画在 1.75 下最清晰 -->
    <svg v-if="checked" class="sel-mark" viewBox="0 0 16 16" aria-hidden="true">
      <polyline points="3.5 8.5 6.5 11.5 12.5 5" />
    </svg>
    <!-- 横线：部分选中（全选按钮在"选了但没选满"时的态） -->
    <span v-else-if="indeterminate" class="sel-dash" aria-hidden="true"></span>
  </button>
</template>

<script setup lang="ts">
/**
 * 多选勾选框
 *
 * # 职责
 * 订阅栏与实体管理页签的批量模式共用同一个勾选框，避免两处各写一套
 * （尺寸 / 色彩 / 焦点环稍有差异，并排出现时就会显得"不是一个应用"）。
 *
 * # 为什么点击要 stop
 * 批量模式下整行点击也是"勾选/取消"，若勾选框自身的事件继续冒泡，
 * 一次点击会被行与勾选框各处理一次，净效果是"点了没反应"。
 * 因此这里 stopPropagation，并把目标状态通过 `change` 抛给父组件——
 * 父组件只需处理一个入口，行的点击则另行处理。
 *
 * # 参数
 * * `checked` - 是否选中
 * * `indeterminate` - 部分选中（仅用于全选按钮；选中态优先，故 checked 为真时不显示横线）
 * * `label` - 无障碍名称（读屏播报用）
 * * `disabled` - 禁用态
 *
 * # 事件
 * * `change` - 点击后抛出目标状态（`!checked`），由父组件决定是否落地
 */

const props = withDefaults(
  defineProps<{
    /** 是否选中 */
    checked: boolean
    /** 部分选中（全选按钮在半选时使用） */
    indeterminate?: boolean
    /** 无障碍名称 */
    label: string
    /** 是否禁用 */
    disabled?: boolean
  }>(),
  { indeterminate: false, disabled: false },
)

const emit = defineEmits<{
  (e: 'change', value: boolean): void
}>()

/**
 * 点击切换
 *
 * @returns 无返回值；副作用为抛出目标状态（取反）
 */
function toggle(): void {
  if (props.disabled) return
  emit('change', !props.checked)
}
</script>

<style scoped>
.sel-box {
  /* 抹掉 button 默认外观，让盒子完全由下面的几何控制 */
  appearance: none;
  -webkit-appearance: none;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  width: 16px;
  height: 16px;
  padding: 0;
  /* 未选中态用三成色阶的灰：纯 --border 在白色卡片上几乎看不见，
     直接上 text-tertiary 又太重，压过同行的标题 */
  border: 1.5px solid color-mix(in srgb, var(--text-tertiary) 55%, transparent);
  border-radius: 4px;
  background: transparent;
  color: var(--tone-fg);
  cursor: pointer;
  transition:
    background var(--dur, 0.15s) var(--ease, ease),
    border-color var(--dur, 0.15s) var(--ease, ease);
}

/* 未选中时 hover：只提示"可点"，不改尺寸（尺寸变化会让整行文字抖动） */
.sel-box:hover:not(:disabled) {
  border-color: var(--text-tertiary, var(--text-secondary));
}

.sel-box.checked,
.sel-box.mixed {
  background: var(--primary);
  border-color: var(--primary);
}

.sel-mark {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.75;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.sel-dash {
  width: 8px;
  height: 1.5px;
  border-radius: 1px;
  background: currentColor;
}

.sel-box:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

/* 键盘聚焦必须可见：批量模式下会连续操作多个勾选框 */
.sel-box:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 2px;
}
</style>
