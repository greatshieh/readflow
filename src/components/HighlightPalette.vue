<template>
  <!-- 高亮调色板：在正文里选中文字后浮出。
       宿主给了坐标（`x` / `y`）就贴着鼠标落位，否则退回"工具条下方居中"的旧行为
       （笔记编辑器与 PDF 查看器目前没传坐标）。

       为什么要贴着鼠标：长文读到屏幕下半部分划选时，顶部居中的调色板与选区隔着
       大半个屏幕，视觉上根本连不到一起，用户会以为"没选中"或"没反应"。

       `@mousedown.prevent` 是必需的：点色块会先触发一次 mousedown，浏览器默认会在
       那一刻折叠文档选区，等到 click 再读 `window.getSelection()` 往往已经空了
       （选区快照虽已在 mouseup 时存好，但阻止折叠能少一条依赖）。
       内部按钮都用 `@click.stop`：不让点击冒泡到 document 的浮层外点关闭逻辑。 -->
  <div
    ref="rootEl"
    class="highlight-palette"
    :class="{ 'is-anchored': pos !== null }"
    :style="pos ? { left: `${pos.left}px`, top: `${pos.top}px` } : undefined"
    @mousedown.prevent
  >
    <!-- 选色态 -->
    <template v-if="!annotating">
      <span class="palette-hint">高亮</span>
      <button
        v-for="c in colors"
        :key="c.key"
        class="palette-swatch"
        :class="`swatch-${c.key}`"
        :title="c.label"
        @click.stop="emit('pick', c.key)"
      ></button>

      <span class="palette-sep" aria-hidden="true"></span>

      <!-- 批注入口：不是为了"高亮 + 附带一句话"，而是把划重点升级成写判断。
           写在这里而不是要求用户先高亮再点正文里的 mark，是因为划线的那一刻
           正是有想法的那一刻。 -->
      <button class="palette-note-btn" title="高亮并写一句批注" @click.stop="startAnnotate">
        写批注
      </button>

      <!-- 右侧扩展位：「挂到论点」入口由宿主 ContentColumn 注入。
           用插槽而不是把论点逻辑塞进来：调色板只认颜色，不认识论点域。 -->
      <span v-if="$slots.extra" class="palette-sep" aria-hidden="true"></span>
      <slot name="extra"></slot>
      <button class="palette-cancel" @click.stop="emit('cancel')">取消</button>
    </template>

    <!-- 批注输入态：同一浮层内切换，不另开弹窗——划线时的想法稍纵即逝，
         再弹一层会打断"选中 → 写 → 确认"这条连续动作 -->
    <template v-else>
      <textarea
        ref="noteInput"
        v-model="noteText"
        class="palette-note-input"
        rows="2"
        placeholder="写一句你的判断（Enter 保存，Shift+Enter 换行）"
        @keydown.enter.exact.prevent="confirmAnnotate"
        @keydown.esc.stop.prevent="annotating = false"
      ></textarea>
      <div class="palette-note-actions">
        <button class="palette-note-cancel" @click.stop="annotating = false">返回</button>
        <button class="palette-note-save" @click.stop="confirmAnnotate">保存</button>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
/**
 * 高亮调色板（正文里选中文字后浮出的四色选择器 + 批注入口）
 *
 * # 职责
 * 把可选颜色渲染成一排色块、把"选了哪一色 / 取消"抛给父组件。
 * 颜色清单由父组件传入而非常量内联——它属于"高亮功能的可用色板"这一业务约定，
 * 与调色板的外观无关。
 *
 * # 批注为什么固定用黄色
 * 批注的可识别性靠正文里的小角标，不靠底色；再给批注加一层选色，用户要在
 * "写批注"之前先做一次无意义的颜色决策。四色留给纯高亮。
 *
 * # 为什么 @mousedown.prevent 必须留在这里
 * 阻止 mousedown 默认行为是"点色块时保住选区"的关键，属于本组件的交互契约，
 * 不能上提到父容器（父容器还包着别的元素，一律 prevent 会误伤文本选择）。
 */
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'

const props = defineProps<{
  /** 可选的高亮色板（key 同时决定色块样式类 `swatch-{key}`） */
  colors: { key: string; label: string }[]
  /** 锚点横坐标（视口坐标系，通常是鼠标松开处）；缺省则不跟随 */
  x?: number | null
  /** 锚点纵坐标 */
  y?: number | null
}>()

const emit = defineEmits<{
  /** 选中某个颜色，携带其 key */
  (e: 'pick', key: string): void
  /** 高亮 + 批注：颜色固定 yellow，由父组件决定怎么建 */
  (e: 'annotate', note: string): void
  /** 取消本次高亮 */
  (e: 'cancel'): void
}>()

/** 是否处于批注输入态 */
const annotating = ref(false)
const noteText = ref('')
const noteInput = ref<HTMLTextAreaElement | null>(null)
const rootEl = ref<HTMLElement | null>(null)

/**
 * 落位坐标（null = 不跟随鼠标，用 CSS 里的顶部居中）
 *
 * 存绝对像素而不是只存锚点：贴边翻转、左右收拢都要用自身宽高算，
 * 每次重算都要量一次 DOM，把结果缓存下来渲染层就只剩赋值。
 */
const pos = ref<{ left: number; top: number } | null>(null)

/** 视口留白：贴着窗口边缘的浮层看起来像被切掉了一块 */
const VIEWPORT_GAP = 8
/** 浮层与鼠标之间的间隙：盖住选中的文字就白选了一次 */
const ANCHOR_GAP = 12

/**
 * 按锚点算落位：默认落在鼠标下方，下方放不下翻到上方，左右越界则收拢
 *
 * @returns 无返回值；结果写入 `pos`；没有锚点或元素未挂载时置空（退回 CSS 默认）
 */
function place(): void {
  if (props.x == null || props.y == null) {
    pos.value = null
    return
  }
  const el = rootEl.value
  if (!el) return
  // 切到批注输入态后浮层会变高变宽，所以每次都要现量，不能缓存首次尺寸
  const rect = el.getBoundingClientRect()
  const maxLeft = window.innerWidth - rect.width - VIEWPORT_GAP
  const left = Math.min(Math.max(props.x - rect.width / 2, VIEWPORT_GAP), Math.max(VIEWPORT_GAP, maxLeft))

  const below = props.y + ANCHOR_GAP
  const above = props.y - rect.height - ANCHOR_GAP
  const fitsBelow = below + rect.height + VIEWPORT_GAP <= window.innerHeight
  // 下方放不下就翻到上方；上方也放不下（窗口太矮）时贴底，至少保证整条可见
  const top = fitsBelow
    ? below
    : above >= VIEWPORT_GAP
      ? above
      : Math.max(VIEWPORT_GAP, window.innerHeight - rect.height - VIEWPORT_GAP)

  pos.value = { left, top }
}

/** 锚点或自身尺寸变化后重新落位（等 DOM 更新完再量） */
watch(
  () => [props.x, props.y, annotating.value] as const,
  () => void nextTick(place),
)

/**
 * 窗口尺寸变化：贴着鼠标的浮层在窗口变窄后可能溢出
 *
 * 只重算不关闭——用户可能只是拖了一下窗口，还没选完色。
 */
function onResize(): void {
  if (pos.value) place()
}

onMounted(() => {
  void nextTick(place)
  window.addEventListener('resize', onResize)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', onResize)
})

function startAnnotate(): void {
  annotating.value = true
  noteText.value = ''
  void nextTick(() => noteInput.value?.focus())
}

function confirmAnnotate(): void {
  const text = noteText.value.trim()
  if (!text) {
    // 空批注等于普通高亮：不拦着用户，按黄色高亮处理更符合预期
    emit('pick', 'yellow')
    annotating.value = false
    return
  }
  emit('annotate', text)
  annotating.value = false
  noteText.value = ''
}
</script>

<style scoped>
.highlight-palette {
  position: absolute;
  /* 落在工具条（约 44px 高）下方，避免遮住已读/收藏/译文等按钮 */
  top: 56px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 100;
  display: flex;
  align-items: center;
  gap: var(--sp-05);
  padding: var(--sp-05) var(--sp-15);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-hover);
}

/* 跟随鼠标：改用视口坐标，left/top 由脚本给（见 place）。
   `transform` 必须清掉——它来自上面那套"居中"定位，留着会把落位整体左移半宽。
   用 fixed 而不是 absolute：选区在滚动容器里，absolute 会随容器滚动而与文字脱开。 */
.highlight-palette.is-anchored {
  position: fixed;
  transform: none;
}
.palette-hint { font-size: var(--fs-sm); color: var(--text-tertiary); }
/* 扩展位与色板之间的竖分隔线 */
.palette-sep {
  width: 1px;
  height: 16px;
  background: var(--border);
  margin: 0 var(--sp-1);
}
.palette-swatch {
  width: 20px;
  height: 20px;
  border-radius: 50%;
  border: 2px solid transparent;
  cursor: pointer;
  /* 只过渡描边：色板自己是"可选的颜色"，不该在悬停时变形 */
  transition: border-color var(--dur) var(--ease);
}
/* 四档底色取自全局令牌：随主题切换，组件内不写具体色值 */
.swatch-yellow { background: var(--hl-yellow); }
.swatch-green { background: var(--hl-green); }
.swatch-blue { background: var(--hl-blue); }
.swatch-pink { background: var(--hl-pink); }
/* 悬停只把描边加重一档。原先是放大到 1.2 倍——四个色板同时可悬停，
   每个都跳一下，读作"这几个东西很不稳定"。 */
.palette-swatch:hover { border-color: var(--text-tertiary); }
.palette-swatch:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}
.palette-cancel {
  border: none;
  background: none;
  cursor: pointer;
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
  padding: var(--sp-1) var(--sp-05);
  font-family: inherit;
}
.palette-cancel:hover { color: var(--text-primary); }

.palette-note-btn {
  border: none;
  background: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-sm);
  color: var(--text-secondary);
  padding: var(--sp-1) var(--sp-1);
  border-radius: var(--r-sm);
}
.palette-note-btn:hover {
  color: var(--primary-text);
  background: var(--primary-soft);
}

/* 批注输入态：整条浮层变成竖向布局，宽度给够才能写得开 */
.palette-note-input {
  width: 380px;
  resize: none;
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  padding: var(--sp-1) var(--sp-2);
  font-family: inherit;
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-primary);
  background: var(--surface-muted);
  outline: none;
}
.palette-note-input:focus {
  border-color: var(--primary);
}
.palette-note-actions {
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
}
.palette-note-save,
.palette-note-cancel {
  border: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-xs);
  padding: 3px 10px;
  border-radius: var(--r-sm);
}
.palette-note-save {
  background: var(--primary-solid);
  color: var(--primary-solid-fg, #fff);
}
.palette-note-cancel {
  background: transparent;
  color: var(--text-tertiary);
}
.palette-note-cancel:hover {
  color: var(--text-primary);
}
</style>
