<template>
  <!-- 列表顶部固定操作条：对齐 Folo 的文章列表头部。
       搜索框吃掉按钮之外的全部宽度（flex:1），其余图标按钮被推到最右。 -->
  <div class="list-toolbar">
    <div class="tb-actions">
      <!-- 文章搜索：后端全文检索（覆盖标题 / 正文 / 摘要，含中文）。
           防抖与结果消费在父组件（ArticleColumn）——本组件只负责 v-model 与清空入口。
           类名 .tb-search 被 App.vue 的「/」快捷键按选择器查找，不可改名。 -->
      <div class="tb-search">
        <svg class="s-icon" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <circle cx="11" cy="11" r="8"></circle>
          <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
        </svg>
        <input type="text" placeholder="搜索文章（标题/正文）..." v-model="articlesStore.search" />
        <!-- 清空搜索：点击后回到本地列表，避免残留后端结果 -->
        <button v-if="searchActive" class="tb-search-clear" @click="emit('clear-search')" aria-label="清空">×</button>
      </div>
      <!-- 排序下拉：自排序栏（ArticleSortBar，已删除）合并进本操作条，
           列表栏省出一整行 chrome。展示态直读 store 的 sortMode（只读），
           动作 emit 回父组件——清缩略图缓存与重载归父组件所有。
           紧凑触发器（28px）与右侧图标按钮同一行高，见 .tb-sort。 -->
      <AppSelect
        class="tb-sort"
        width="auto"
        :model-value="articlesStore.sortMode"
        :options="SORT_OPTIONS"
        @change="onSortChange"
      />
      <!-- 书签视图的分组维度下拉：与排序同处一行，仅在书签视图露出 -->
      <AppSelect
        v-if="articlesStore.viewFilter === 'bookmarked'"
        class="tb-sort"
        width="auto"
        :model-value="groupMode"
        :options="GROUP_OPTIONS"
        @change="onGroupChange"
      />
      <!-- 标签范围指示：侧边栏选中标签后出现。标签是范围而非叠加筛选，
           必须有一个显式的"当前处于某标签视图"指示与退出入口，否则用户会误以为
           列表变空是 bug（实际是被标签过滤了） -->
      <button
        v-if="activeTag"
        class="tb-tag"
        :style="{ '--tag-c': tagColorVar(activeTag.color) }"
        @click="emit('clear-tag-scope')"
        :title="`退出标签视图：${activeTag.name}`"
      >
        <span class="tb-tag-dot"></span>
        <span class="tb-tag-name">{{ activeTag.name }}</span>
        <span class="tb-tag-x">×</span>
      </button>
      <!-- 筛选与操作：原先六个图标按钮横排，挤得搜索框只剩几十像素。
           折叠为一个「展开」按钮，面板内每项带文字标签——收起后纯图标没人认得出。
           触发按钮右上角小圆点 = 有筛选正在生效，避免折叠后激活态彻底消失。 -->
      <div ref="moreRef" class="tb-more">
        <button
          class="tb-icon tb-more-trigger"
          :class="{ 'is-active': moreActive }"
          @click="moreOpen = !moreOpen"
          :title="moreActive ? '筛选与操作（有筛选生效）' : '筛选与操作'"
          :aria-expanded="moreOpen"
          aria-haspopup="true"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" class="tb-more-chevron" :class="{ open: moreOpen }">
            <polyline points="6 9 12 15 18 9"></polyline>
          </svg>
          <span v-if="moreActive" class="tb-more-dot" aria-hidden="true"></span>
        </button>
        <!-- 面板 absolute 定位在列容器（overflow:hidden）内向下展开；
             z-index 高于列表分组头（2）与反馈浮层以下，不遮挡弹窗层 -->
        <div v-if="moreOpen" class="tb-more-panel" role="menu">
          <button class="tb-more-item" :class="{ active: articlesStore.viewFilter === 'unread' }" @click="articlesStore.toggleViewFilter('unread')" role="menuitemcheckbox" :aria-checked="articlesStore.viewFilter === 'unread'">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"></path>
              <circle cx="12" cy="12" r="3"></circle>
            </svg>
            <span>仅显示未读</span>
          </button>
          <button class="tb-more-item" :class="{ active: articlesStore.viewFilter === 'bookmarked' }" @click="articlesStore.toggleViewFilter('bookmarked')" role="menuitemcheckbox" :aria-checked="articlesStore.viewFilter === 'bookmarked'">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path>
            </svg>
            <span>仅显示书签</span>
          </button>
          <button class="tb-more-item" :class="{ active: articlesStore.viewFilter === 'liked' }" @click="articlesStore.setViewFilter(articlesStore.viewFilter === 'liked' ? 'all' : 'liked')" role="menuitemcheckbox" :aria-checked="articlesStore.viewFilter === 'liked'">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <path d="M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z"></path>
            </svg>
            <span>仅显示喜欢</span>
          </button>
          <button class="tb-more-item" :class="{ active: articlesStore.viewFilter === 'skipped' }" @click="articlesStore.setViewFilter(articlesStore.viewFilter === 'skipped' ? 'all' : 'skipped')" role="menuitemcheckbox" :aria-checked="articlesStore.viewFilter === 'skipped'">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19m-6.72-1.07a3 3 0 1 1-4.24-4.24"></path>
              <line x1="1" y1="1" x2="23" y2="23"></line>
            </svg>
            <span>仅显示跳过</span>
          </button>
          <!-- 分隔线把「筛选」与「动作」分开，两者语义不同：前者切换视图并保留面板，后者执行后收起 -->
          <div class="tb-more-sep" role="separator"></div>
          <button class="tb-more-item" @click="runAction('refresh')" :disabled="feedsStore.refreshing" role="menuitem">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" :class="{ spinning: feedsStore.refreshing }">
              <polyline points="23 4 23 10 17 10"></polyline>
              <polyline points="1 20 1 14 7 14"></polyline>
              <path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path>
            </svg>
            <span>{{ feedsStore.selectedFeed ? '刷新当前源' : '刷新全部' }}</span>
          </button>
          <button class="tb-more-item" @click="runAction('mark-all')" :disabled="unreadInScope === 0" role="menuitem">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <polyline points="9 11 12 14 22 4"></polyline>
              <path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"></path>
            </svg>
            <span>全部标记已读</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 文章列表顶部操作条（ArticleColumn 的头部控件区）
 *
 * # 职责
 * 渲染列表顶端那一排控件：搜索框、排序（及书签视图的分组）下拉、
 * 标签范围指示、折叠的筛选/操作面板（未读 / 书签 / 喜欢 / 跳过 / 刷新 / 全部已读）。
 * 2026-11-26 起，原独立的排序栏（ArticleSortBar）并入本行，列表栏少一行 chrome。
 * 2026-12-18：六个图标按钮折叠进「展开」面板，把横向空间还给搜索框。
 *
 * # 为什么是「直接写 store + 事件回调」的混合边界
 * - 搜索词、视图筛选（viewFilter）只改 store 状态：父组件的范围键 watcher 会据此重新
 *   拉取列表，因此这里直接读写 store 更短，也避免把两个双向绑定再透传一层；
 * - 排序 / 分组切换、刷新、全部已读、清空搜索、退出标签视图要触发父组件的动作
 *   （重载列表 / 清缩略图缓存 / 弹提示 / 复位后端结果），一律 emit 出去，
 *   由父组件决定怎么做——组件不掌握"重新取数"这件事。
 *
 * # 依赖的全局选择器
 * `.tb-search input` 被 `App.vue` 的「/」快捷键用 `document.querySelector` 查找并聚焦，
 * 类名不可改名（改名不会报错，只是快捷键静默失效）。
 */

import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import AppSelect from './AppSelect.vue'
import type { SelectOption } from './AppSelect.vue'
import { useArticlesStore, type ArticleSortKey } from '@/stores/articles'
import { useFeedsStore } from '@/stores/feeds'
import { tagColorVar } from '@/stores/tags'
import type { Tag } from '@/types'

const props = defineProps<{
  /** 当前生效的标签范围（null 表示不按标签筛选）；由父组件从 tags 目录反查后传入 */
  activeTag: Tag | null
  unreadInScope: number
  /** 书签视图的分组维度（父组件持有，经本组件透传给分组下拉） */
  groupMode: 'tag' | 'time'
}>()

const emit = defineEmits<{
  /** 请求清空搜索（复位搜索框与后端结果） */
  (e: 'clear-search'): void
  /** 请求退出标签视图（回到全部文章） */
  (e: 'clear-tag-scope'): void
  (e: 'refresh'): void
  (e: 'mark-all'): void
  /** 切换排序方式；清缓存与重载逻辑在父组件 */
  (e: 'change-sort', key: ArticleSortKey): void
  (e: 'update:groupMode', mode: 'tag' | 'time'): void
}>()

const articlesStore = useArticlesStore()
const feedsStore = useFeedsStore()

/** 是否处于后端全文搜索模式（搜索框非空），决定清空按钮是否显示 */
const searchActive = computed<boolean>(() => articlesStore.search.trim().length > 0)

/** 折叠面板开合状态（组件本地 UI 态，不落 store） */
const moreOpen = ref(false)
/** 展开按钮的容器 ref：点击外部关闭面板时要判断事件是否落在容器内 */
const moreRef = ref<HTMLElement | null>(null)
/** 任一筛选项生效：折叠后仍需一个可见信号，否则用户不知道列表被过滤了 */
const moreActive = computed<boolean>(() =>
  articlesStore.viewFilter !== 'all',
)

/** 点击面板外关闭：用冒泡到 document 的 click 判断，命中容器内部则忽略 */
function onDocumentClick(e: MouseEvent) {
  if (moreOpen.value && !moreRef.value?.contains(e.target as Node)) {
    moreOpen.value = false
  }
}
onMounted(() => document.addEventListener('click', onDocumentClick))
onBeforeUnmount(() => document.removeEventListener('click', onDocumentClick))

/** 刷新 / 全部已读这类一次性动作：执行后收起面板 */
function runAction(action: 'refresh' | 'mark-all') {
  moreOpen.value = false
  // emit 的每个事件签名是独立重载，TS 不接受联合字面量直接调用，须分支
  if (action === 'refresh') emit('refresh')
  else emit('mark-all')
}

/** 排序下拉的可选项：key 与原排序栏一致，直接对应后端 `articles_list` 的 sort 参数 */
const SORT_OPTIONS: SelectOption[] = [
  { value: 'latest', label: '最新' },
  { value: 'score', label: '重要' },
  { value: 'title', label: '名称' }
]

const GROUP_OPTIONS: SelectOption[] = [
  { value: 'tag', label: '按标签分组' },
  { value: 'time', label: '按时间分组' }
]

/** 排序下拉选中：AppSelect 回传 string | number，收窄为排序键后上抛 */
function onSortChange(value: string | number) {
  emit('change-sort', value as ArticleSortKey)
}

/** 分组下拉选中：同上，收窄为分组维度后上抛 */
function onGroupChange(value: string | number) {
  emit('update:groupMode', value as 'tag' | 'time')
}
</script>

<style scoped>
/* 顶部固定操作条：吸顶在列表之上，宽度与列表一致，不随列表滚动。
   仅剩一组操作按钮（tb-actions），flex-end 使其整体靠右对齐 */
.list-toolbar {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--sp-2);
  padding: var(--sp-15) var(--sp-3);
  flex-shrink: 0;
  border-bottom: 1px solid var(--border);
  /* 透明：面板已是统一表面，这里若铺 --surface 会在顶部形成一条不透明横带，
     把表面"截断"成上下两段。只需要一条分隔线表达边界。 */
  background: transparent;
}
.tb-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  /* 占满操作条剩余宽度：搜索框吃掉按钮之外的全部空间，图标按钮被推到最右 */
  flex: 1;
  min-width: 0;
}
/* 搜索框容器：flex:1 让输入框尽可能宽（"尽量大"的诉求在此落地），
   min-width:0 允许其在极窄列宽下正常收缩而不撑破工具条 */
.tb-search {
  position: relative;
  display: flex;
  align-items: center;
  flex: 1;
  min-width: 0;
}
.tb-search input {
  width: 100%;
  height: 28px;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 0 var(--sp-2) 0 28px;
  font-size: var(--fs-sm);
  background: var(--fill);
  color: var(--text-primary);
  outline: none;
  transition: border-color 0.15s, background 0.15s;
}
.tb-search input:focus { border-color: var(--primary); background: var(--cap-feed); }
.tb-search input::placeholder { color: var(--text-tertiary); }
.tb-search .s-icon {
  position: absolute;
  left: 9px;
  top: 50%;
  transform: translateY(-50%);
  color: var(--text-tertiary);
  pointer-events: none;
}
/* 搜索清空按钮：搜索激活时显示在输入框右侧，点击复位搜索 */
.tb-search-clear {
  position: absolute;
  right: 6px;
  top: 50%;
  transform: translateY(-50%);
  border: none;
  background: none;
  cursor: pointer;
  color: var(--text-tertiary);
  font-size: var(--fs-lg);
  line-height: 1;
  padding: 0 var(--sp-1);
}
.tb-search-clear:hover { color: var(--text-primary); }
/* 操作条图标按钮：仿 Folo 的轻量图标按钮 */
.tb-icon {
  width: 30px;
  height: 28px;
  border-radius: var(--r-md);
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  color: var(--text-tertiary);
  transition: background var(--dur) var(--ease), border-color var(--dur) var(--ease), color var(--dur) var(--ease);
  border: none;
  background: none;
  flex-shrink: 0;
}
.tb-icon:hover { background: var(--fill); color: var(--text-primary); }
.tb-icon.active { background: var(--primary-tint); color: var(--primary-text); }
.tb-icon:disabled { opacity: 0.5; cursor: default; }
.tb-icon svg { width: 15px; height: 15px; }
/* ── 折叠面板 ──
   容器相对定位作为面板锚点；触发按钮复用 .tb-icon 的尺寸与配色。 */
.tb-more {
  position: relative;
  flex-shrink: 0;
}
.tb-more-trigger { position: relative; }
/* 折叠 chevron：打开时翻转 180° 指向上方，暗示再点收起 */
.tb-more-chevron { transition: transform var(--dur) var(--ease); }
.tb-more-chevron.open { transform: rotate(180deg); }
/* 激活小圆点：折叠后 viewFilter 的可见信号。定位在按钮右上角，
   不额外占宽度；is-active 沿用 .tb-icon.active 的整块底色，圆点再补一层语义。 */
.tb-more-dot {
  position: absolute;
  top: 3px;
  right: 3px;
  width: 5px;
  height: 5px;
  border-radius: var(--r-pill);
  background: var(--primary);
  pointer-events: none;
}
.tb-more-trigger.is-active { background: var(--primary-tint); color: var(--primary-text); }
/* 面板：右对齐触发按钮，向下展开。z-index 30 高于列表分组头(2)/条目(1)，
   低于操作反馈浮层(50)，不遮挡已存在的 toast。宽度按最长标签「全部标记已读」+ 图标定。 */
.tb-more-panel {
  position: absolute;
  top: calc(100% + 4px);
  right: 0;
  z-index: 30;
  min-width: 156px;
  padding: var(--sp-1);
  background: var(--float-bg);
  border: 1px solid var(--float-edge);
  border-radius: var(--r-md);
  box-shadow: inset 0 1px 0 var(--float-hi), var(--shadow-pop);
}
.tb-more-item {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  width: 100%;
  height: 30px;
  padding: 0 var(--sp-2);
  border: none;
  border-radius: var(--r-sm);
  background: none;
  color: var(--text-secondary);
  font-size: var(--fs-sm);
  white-space: nowrap;
  cursor: pointer;
  transition: background var(--dur) var(--ease), color var(--dur) var(--ease);
}
.tb-more-item:hover { background: var(--fill); color: var(--text-primary); }
.tb-more-item.active { background: var(--primary-tint); color: var(--primary-text); }
.tb-more-item:disabled { opacity: 0.5; cursor: default; }
.tb-more-item svg { width: 14px; height: 14px; flex-shrink: 0; }
/* 分隔线：把「视图筛选」与「一次性动作」分成两组 */
.tb-more-sep {
  height: 1px;
  margin: var(--sp-1) var(--sp-1);
  background: var(--border);
}
/* 刷新中图标旋转（与 feedsStore.refreshing 联动） */
.tb-more-item svg.spinning { animation: spin 0.8s linear infinite; }
/* 排序 / 分组下拉：覆盖 AppSelect 的表单默认（min-width 96px、34px 高、md 字级），
   收成与右侧图标按钮同一行高的紧凑触发器，融进本行而不另起一块 */
.tb-sort {
  min-width: 0;
  width: auto;
  flex-shrink: 0;
}
.tb-sort :deep(.as-trigger) {
  height: 28px;
  padding: 0 24px 0 var(--sp-2);
  font-size: var(--fs-sm);
}
/* 标签范围指示条：表明"列表正在按标签过滤"，点击即退出。
   色彩取该标签自身的颜色（内联 --tag-c），与列表项里的 chip 呼应 */
.tb-tag {
  display: inline-flex;
  align-items: center;
  gap: var(--sp-1);
  height: 24px;
  max-width: 150px;
  padding: 0 var(--sp-15);
  border-radius: var(--r-pill);
  border: 1px solid var(--border);
  background: var(--fill);
  color: var(--text-secondary);
  font-size: var(--fs-xs);
  cursor: pointer;
  flex-shrink: 0;
}
.tb-tag:hover { border-color: var(--border); color: var(--text-primary); background: var(--fill-secondary); }
.tb-tag-dot {
  width: 7px;
  height: 7px;
  border-radius: var(--r-pill);
  background: var(--tag-c, var(--tone-slate));
  flex-shrink: 0;
}
.tb-tag-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tb-tag-x { color: var(--text-tertiary); font-size: 13px; line-height: 1; }
/* 刷新动画关键帧（供面板内刷新项使用） */
@keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
</style>
