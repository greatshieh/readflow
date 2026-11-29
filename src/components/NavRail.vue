<template>
  <!-- 左侧导航栏（桌面化改版的核心入口）。
       职责单一：七种主屏模式的一等公民常驻入口 + 底部的设置 / 快捷键。
       任何弹窗形态的功能（研究工作台弹窗等）保留原入口，本栏不重复承载——
       这里表达的是"模式"，不是"动作"。 -->
  <nav class="nav-rail" role="navigation" aria-label="主导航">
    <!-- 模式切换：点击切 mainView，再次点击当前模式回到文章阅读（toggle 语义） -->
    <ul class="nav-rail-modes" role="list">
      <li v-for="item in MODES" :key="item.view">
        <button
          class="nav-rail-btn"
          :class="{ active: uiStore.mainView === item.view }"
          :aria-current="uiStore.mainView === item.view ? 'page' : undefined"
          :title="item.label"
          :aria-label="item.label"
          type="button"
          @click="select(item.view)"
        >
          <component :is="item.icon" class="nav-rail-icon" />
          <span class="nav-rail-label">{{ item.label }}</span>
        </button>
      </li>
    </ul>

    <!-- 底部：快捷键一览。设置入口统一收敛到 TitleBar 齿轮按钮（右上角），
         一处一处不重复；快捷键是键盘用户的常用入口，保留在此 -->
    <div class="nav-rail-bottom">
      <button
        class="nav-rail-btn"
        type="button"
        title="快捷键一览"
        aria-label="快捷键一览"
        @click="openShortcuts"
      >
        <IconKeyboard class="nav-rail-icon" />
        <span class="nav-rail-label">快捷键</span>
      </button>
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
 * # 与 ui store 的关系
 * 只读写 `mainView`（经 setMainView / setMainView('articles')），
 * 不持有任何本地状态——激活态完全由 store 派生，多入口（快捷键、菜单）切换时
 * 本栏自动跟随。
 */
import { markRaw } from 'vue'
import { useUiStore, type MainView } from '@/stores/ui'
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
/* 窄栏（56px）：只放图标，靠 title / aria 提供名称。
   背景、发丝线与三栏体系一致：shell 底色 + 右侧 1px 分区线。 */
.nav-rail {
  flex-shrink: 0;
  width: 56px;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  background: var(--shell-bg);
  border-right: 1px solid var(--shell-hair);
  padding: var(--sp-2) 0;
}

.nav-rail-modes {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
}

.nav-rail-btn {
  width: 100%;
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  border: none;
  background: none;
  padding: var(--sp-15) 0;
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
.nav-rail-btn.active {
  color: var(--primary-text);
}
/* 激活指示：左侧 2px 短竖线。窄栏里放不下底色块 + 文字的双层表达，
   一条贴边的短竖线是桌面应用导航栏（邮件客户端侧栏）的通用语言 */
.nav-rail-btn.active::before {
  content: '';
  position: absolute;
  left: 0;
  top: 50%;
  transform: translateY(-50%);
  width: 2px;
  height: 18px;
  border-radius: var(--r-pill);
  background: var(--primary);
}
.nav-rail-icon {
  width: 20px;
  height: 20px;
}
.nav-rail-label {
  font-size: 10px;
  line-height: 1;
  /* 10px 汉字接近可读下限，只作图标旁注；真正名称由 title / aria 提供 */
}

/* 底部应用级入口：与模式区之间留出弹性空隙，永远贴底 */
.nav-rail-bottom {
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
  padding-top: var(--sp-2);
  border-top: 1px solid var(--shell-hair);
  margin-top: var(--sp-2);
}
</style>
