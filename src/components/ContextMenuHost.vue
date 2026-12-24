<template>
  <!-- 全应用唯一的右键菜单实例。
       菜单本体（定位 / 子菜单 / 键盘导航 / 关闭策略）见 ContextMenu.vue；
       这里只把中央 store 的状态接到它上面，让六套菜单共用同一个浮层。 -->
  <ContextMenu
    v-if="ctx.menu"
    :items="ctx.menu.items"
    :x="ctx.menu.x"
    :y="ctx.menu.y"
    @select="ctx.select"
    @close="ctx.close()"
  />
</template>

<script setup lang="ts">
/**
 * 右键菜单宿主（单实例）
 *
 * # 为什么挂在这里而不是各自组件里
 * 订阅源菜单此前是自建实例，文章 / 正文 / 事件 / 实体 / 论点各来一份的话，
 * z-index、关闭时机（Esc / 点外 / 滚动 / 失焦）、键盘导航要维护六份。
 * 一个宿主意味着改一次全生效。
 *
 * # 为什么不需要 props
 * 数据全部来自 `useContextMenuStore`：区域在右键那一刻把 items 与 actions 交进去，
 * 宿主只负责渲染。这样宿主永远不 import 任何业务 store。
 */
import ContextMenu from './ContextMenu.vue'
import { useContextMenuStore } from '@/stores/contextMenu'

const ctx = useContextMenuStore()
</script>
