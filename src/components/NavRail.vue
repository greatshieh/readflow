<template>
  <!-- 左侧导航栏（桌面化改版的核心入口）。
       职责单一：七种主屏模式的一等公民常驻入口 + 底部的设置 / 快捷键。
       任何弹窗形态的功能（研究工作台弹窗等）保留原入口，本栏不重复承载——
       这里表达的是"模式"，不是"动作"。 -->
  <nav class="nav-rail" role="navigation" aria-label="主导航">
    <!-- 模式切换：点击切 mainView，再次点击当前模式回到文章阅读（toggle 语义） -->
    <ul class="nav-rail-modes" role="list">
      <li v-for="item in MODES" :key="item.view">
        <!-- 名称由悬浮提示承载（side="right" 往内容区方向弹），
             不再在图标下方压一行 10px 汉字——那是低于可读下限的糊字。
             delay 120ms：七个图标纵向只隔 4px，鼠标扫过时立即弹会连闪七个浮层。 -->
        <AppTooltip :content="item.label" side="right" :delay="120" :block="true">
          <button
            class="nav-rail-btn"
            :class="{ active: uiStore.mainView === item.view }"
            :aria-current="uiStore.mainView === item.view ? 'page' : undefined"
            :aria-label="item.label"
            type="button"
            @click="select(item.view)"
          >
            <component :is="item.icon" class="nav-rail-icon" />
          </button>
        </AppTooltip>
      </li>
    </ul>

    <!-- 底部：快捷键一览。设置入口统一收敛到 TitleBar 齿轮按钮（右上角），
         一处一处不重复；快捷键是键盘用户的常用入口，保留在此 -->
    <div class="nav-rail-bottom">
      <AppTooltip content="快捷键一览" side="right" :delay="120" :block="true">
        <button class="nav-rail-btn" type="button" aria-label="快捷键一览" @click="openShortcuts">
          <IconKeyboard class="nav-rail-icon" />
        </button>
      </AppTooltip>
    </div>
  </nav>
</template>

<script setup lang="ts">
/**
 * 左侧导航栏（NavRail）
 *
 * # 职责
 * 七种主屏模式（文章 / 今日 / 研究 / 图谱 / 推荐 / 行情 / 复盘）的常驻切换入口，
 * 外加底部的快捷键入口。它是桌面化改版的"一等公民导航"：
 * 功能不再藏在「···更多」菜单与弹窗后面，每个模式都有固定位置。
 * 设置入口统一在 TitleBar 齿轮按钮（右上角），不在本栏重复承载。
 *
 * # 为什么再次点击当前模式回到文章
 * 与既有 toggle 系列方法（toggleGraphView 等）的语义一致：用户点当前模式的
 * 图标，意图几乎总是"我点错了 / 我想回去"，直接落回文章阅读比"无事发生"更可解释。
 *
 * # 图标方案
 * unplugin-icons + 本地 @iconify-json/lucide：构建期把 SVG 编译进产物，
 * 运行时零网络请求。新增图标直接 `import IconX from '~icons/lucide/xxx'`，
 * 无需手写 SVG，也无需引入运行时图标加载器。
 *
 * # 名称的承载方式（2026-12-01 改）
 * 原先是"图标 + 10px 汉字"上下堆叠。10px 汉字已在可读下限以下，笔画糊成一团，
 * 且按钮为了塞下两行撑到 50px 高。现在文字完全退出常驻视觉，改由悬浮提示提供：
 * 常驻态只有图标，提示由 AppTooltip 在右侧弹出。`aria-label` 保留，
 * 读屏与键盘用户的语义不丢。
 *
 * # 与 ui store 的关系
 * 只读写 `mainView`（经 setMainView / setMainView('articles')），
 * 不持有任何本地状态——激活态完全由 store 派生，多入口（快捷键、菜单）切换时
 * 本栏自动跟随。
 */
import { markRaw } from 'vue'
import { useUiStore, type MainView } from '@/stores/ui'
import AppTooltip from './AppTooltip.vue'
import IconNewspaper from '~icons/lucide/newspaper'
import IconListTodo from '~icons/lucide/list-todo'
import IconMicroscope from '~icons/lucide/microscope'
import IconWaypoints from '~icons/lucide/waypoints'
import IconSparkles from '~icons/lucide/sparkles'
import IconCandlestick from '~icons/lucide/chart-candlestick'
import IconNotebookPen from '~icons/lucide/notebook-pen'
import IconKeyboard from '~icons/lucide/keyboard'

const uiStore = useUiStore()

interface ModeItem {
  view: MainView
  label: string
  icon: typeof IconNewspaper
}

/**
 * 模式清单（顺序即渲染顺序）
 *
 * # 排序依据
 * 使用频率从高到低：阅读是默认模式置顶；今日待办是每天开机的第一站；
 * 研究与图谱是深度使用区；推荐与行情、复盘靠后。
 *
 * # markRaw 的原因
 * 图标组件对象放进普通对象数组会被 Vue 的响应式系统深度代理，
 * 组件对象被代理后渲染时会有无谓的开销（开发态还会有性能告警）。
 */
const MODES: ModeItem[] = [
  { view: 'articles', label: '阅读', icon: markRaw(IconNewspaper) },
  { view: 'today', label: '今日', icon: markRaw(IconListTodo) },
  { view: 'research', label: '研究', icon: markRaw(IconMicroscope) },
  { view: 'graph', label: '图谱', icon: markRaw(IconWaypoints) },
  { view: 'recommend', label: '推荐', icon: markRaw(IconSparkles) },
  { view: 'market', label: '行情', icon: markRaw(IconCandlestick) },
  { view: 'review', label: '复盘', icon: markRaw(IconNotebookPen) },
]

/**
 * 点击模式项
 *
 * @param view - 目标视图；与当前相同则回到文章阅读（toggle 语义，见组件头注释）
 */
function select(view: MainView) {
  if (uiStore.mainView === view) {
    uiStore.setMainView('articles')
    return
  }
  uiStore.setMainView(view)
}

/** 打开快捷键一览：派发 window 事件，与 `?` 键走同一条路 */
function openShortcuts() {
  window.dispatchEvent(new CustomEvent('open-shortcuts'))
}
</script>

<style scoped>
/* 纯图标栏（44px）：只放图标，名称走悬浮提示。
   2026-12-01 从 52 收到 44 —— 文字退出后，52px 会显得空；44px 是纯图标栏的常规宽度
   （VS Code / Linear 侧栏同一量级），省下的 8px 还给列表栏。
   左右各留 6px 内边距，让悬停底色块成为悬浮的圆角方块而不是贴边的矩形色带。 */
.nav-rail {
  flex-shrink: 0;
  width: 44px;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  background: var(--shell-bg);
  border-right: 1px solid var(--shell-hair);
  padding: var(--sp-2) var(--sp-05);
}

.nav-rail-modes {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  /* 图标之间 4px：方块按钮本身已有 36px 高，2px 会让七组挤成一根竖条 */
  gap: var(--sp-1);
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
}

/* 极矮窗口下模式区才需要滚。44px 栏宽里 6px 滚动条会挤掉图标本身，
   故隐藏滚动条外观，滚轮 / 触控板仍可滚动——这里不需要"可滚动"的视觉线索。 */
.nav-rail-modes::-webkit-scrollbar {
  width: 0;
}

.nav-rail-btn {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 36px;
  border: none;
  background: none;
  padding: 0;
  cursor: pointer;
  color: var(--text-secondary);
  border-radius: var(--r-md);
  font-family: inherit;
  /* 只过渡真正会变的两个属性（与 ResearchModal 页签同一条结论，别用 all） */
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.nav-rail-btn:hover {
  background: var(--fill);
  color: var(--text-primary);
}
/* 激活态：三道线索同时变化——底色浅紫、图标变主色、左侧短竖线。
   纯图标栏格子里单一线索太轻，容易被相邻图标盖过；三线索叠加才是
   桌面导航栏（邮件客户端 / 投研终端侧栏）的通用激活语言。 */
.nav-rail-btn.active {
  color: var(--primary-text);
  background: var(--primary-tint);
}
.nav-rail-btn.active:hover {
  background: color-mix(in srgb, var(--primary) 16%, transparent);
}
/* 激活指示：栏左边缘的 3px 短竖线。
   按钮相对栏有 6px 内缩（.nav-rail 的左右 padding），故负向偏移 6px 让它落回栏边界，
   与按钮内的激活底色分开——竖线标记"栏的这一段"，底色标记"这个按钮"。 */
.nav-rail-btn.active::before {
  content: '';
  position: absolute;
  left: calc(-1 * var(--sp-05));
  top: 50%;
  transform: translateY(-50%);
  width: 3px;
  height: 20px;
  border-radius: var(--r-pill);
  background: var(--primary);
}
.nav-rail-icon {
  width: 20px;
  height: 20px;
  /* Lucide 源 SVG 自带 stroke-width="2"，这是为 24px 画布设计的线重；
     CSS 覆盖 presentation attribute 即可降到全站基准 1.5，与手写图标保持一致。
     20px 渲染下实际线宽约 1.25 物理像素，比原先 18px（1.125px）更实——
     文字退出后图标是唯一的识别依据，线形必须立得住。 */
  stroke-width: 1.5;
}
/* 激活图标轻微加重：形状本身也成为"当前所在"的线索（不只靠颜色）。
   1.5 → 1.85 是"看得出更实、但不跳成另一套线宽"的幅度。 */
.nav-rail-btn.active .nav-rail-icon {
  stroke-width: 1.85;
}

/* 底部应用级入口：与模式区之间留出弹性空隙，永远贴底 */
.nav-rail-bottom {
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
  padding-top: var(--sp-2);
  border-top: 1px solid var(--shell-hair);
  margin-top: var(--sp-2);
}
</style>
