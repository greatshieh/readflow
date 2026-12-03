<template>
  <!-- 左侧导航栏：四个**空间**的一等公民入口。
       这里表达的是"我要进入哪种空间"（首页 / 列表+正文 / 整幅工作台 / 画布），
       不表达"我要看哪类内容"——内容分类下沉到标题栏的二级页签。
       阅读空间有页签（订阅 / 推荐 / 复盘）；工作台没有（2026-12-02 结构减法：
       它的内核自带左栏，五项就是第二层，页签层已被砍掉，别加回来）。 -->
  <nav class="nav-rail" role="navigation" aria-label="主导航">
    <ul class="nav-rail-modes" role="list">
      <li v-for="item in SPACES" :key="item.space">
        <!-- 名称由悬浮提示承载（side="right" 往内容区方向弹），
             不再在图标下方压一行 10px 汉字——那是低于可读下限的糊字。
             delay 120ms：图标纵向只隔 4px，鼠标扫过时立即弹会连闪数个浮层。 -->
        <AppTooltip :content="item.label" side="right" :delay="120" :block="true">
          <button
            class="nav-rail-btn"
            :class="{ active: uiStore.space === item.space }"
            :aria-current="uiStore.space === item.space ? 'page' : undefined"
            :aria-label="item.label"
            type="button"
            @click="uiStore.setSpace(item.space)"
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
 * 三个空间（阅读 / 工作台 / 图谱）的常驻切换入口，外加底部的快捷键入口。
 * 设置入口统一在 TitleBar 齿轮按钮（右上角），不在本栏重复承载。
 *
 * # 为什么从七项收缩到三项（2026-12-01）
 * 原先是七个并列模式。它们实际上是两层：**空间形态**只有三种
 * （列表+正文 / 整幅仪表盘 / 无限画布），而**内容分类**有七种。
 * 让导航栏直接承载七种内容分类的代价是骨架不稳定：点「推荐」变成两栏、
 * 点「复盘」变成整幅、点「阅读」又回三栏——同一类"列表 + 读"的工作，
 * 三种骨架来回跳，内容左边界在 58 / 316 / 0 三个位置之间变化。
 *
 * 现在导航栏只回答"进入哪种空间"，空间内切换交给标题栏的二级页签，
 * 切换时骨架不动（见 TitleBar.vue 的 .tb-tabs）。
 *
 * # 再次点击当前空间
 * 回到该空间的默认子视图（订阅 / 今日），与原先"点当前图标即回文章"的
 * toggle 语义一致：用户点当前图标，意图几乎总是"我点错了"。逻辑在
 * ui store 的 setSpace 里，与选中态同源，不在本组件里再实现一遍。
 *
 * # 图标方案
 * unplugin-icons + 本地 @iconify-json/lucide：构建期把 SVG 编译进产物，
 * 运行时零网络请求。新增图标直接 `import IconX from '~icons/lucide/xxx'`。
 */
import { markRaw } from 'vue'
import { useUiStore, type Space } from '@/stores/ui'
import AppTooltip from './AppTooltip.vue'
import IconHouse from '~icons/lucide/house'
import IconNewspaper from '~icons/lucide/newspaper'
import IconLayoutDashboard from '~icons/lucide/layout-dashboard'
import IconNotebookPen from '~icons/lucide/notebook-pen'
import IconWaypoints from '~icons/lucide/waypoints'
import IconKeyboard from '~icons/lucide/keyboard'

const uiStore = useUiStore()

interface SpaceItem {
  space: Space
  label: string
  icon: typeof IconNewspaper
}

/**
 * 空间清单（顺序即渲染顺序）
 *
 * # 排序依据
 * 今日置顶：它是"今天先做什么"的分流页，也是跨天启动的落点；阅读其次（最高频）；
 * 资料库紧随阅读——"读"与"写"是相邻的两个动作，中间夹一个工作台会把它们拆开；
 * 工作台是推进项目的地方；图谱是深度使用区，放最后。
 *
 * # markRaw 的原因
 * 图标组件对象放进普通数组会被 Vue 的响应式系统深度代理，渲染时有无谓开销
 * （开发态还会有性能告警）。
 */
const SPACES: SpaceItem[] = [
  { space: 'home', label: '今日', icon: markRaw(IconHouse) },
  { space: 'read', label: '阅读', icon: markRaw(IconNewspaper) },
  // 资料库紧随阅读：读写是相邻的两个动作，读完就记，不该隔着一个工作台。
  // 笔记与导入的研报 PDF 同住这一个空间，按类型分组
  { space: 'notes', label: '资料库', icon: markRaw(IconNotebookPen) },
  { space: 'workbench', label: '工作台', icon: markRaw(IconLayoutDashboard) },
  { space: 'graph', label: '图谱', icon: markRaw(IconWaypoints) },
]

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
  /* 图标之间 4px：方块按钮本身已有 36px 高，2px 会让几组挤成一根竖条 */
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
  /* 只过渡真正会变的两个属性（与研究工作台页签同一条结论，别用 all） */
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
