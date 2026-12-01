<template>
  <!-- 文章条目卡片：列表栏的最小渲染单元，自身就是一个可点击的卡片。
       未读只用两条线索表达：标题字重（未读 600 / 已读 400）+ 标题色。
       行首那个 5px 圆点已删除——它是颜色单线索，与字重重复；而它的定位基准是
       信息块、不是卡片，left:8px 实际压在标题首字上（见 .feed-item-title 上方注释）。 -->
  <div
    class="article-item"
    :class="{ active, unread: !article.is_read }"
    :data-article-id="article.id"
    @click="emit('select', article)"
  >
    <div class="feed-item-info">
      <div class="feed-item-title">{{ article.title }}</div>
      <div class="feed-item-meta">
        <!-- 来源名：仅在聚合视图（全部/未读/标签等跨源列表）下显示。
             单源视图下左栏已高亮选中源，每张卡片再念一遍是冗余，
             且它正是窄栏时挤压时间戳的空间元凶。 -->
        <span class="feed-item-source" v-if="!feedsStore.selectedFeed">
          <span class="source-logo" v-if="feedIcon">
            <img class="source-logo-img" :src="feedIcon" @error="hideBrokenIcon" alt="" />
          </span>
          <span class="source-logo source-letter" v-else>{{ feedName.charAt(0) }}</span>
          {{ feedName }}
        </span>
        <span class="article-time">{{ formatDistance(article.published_at) }}</span>
        <!-- 附件徽标：播客音频 / 视频源一目了然，点击进入正文即见播放器 -->
        <span class="enc-badge" v-if="article.enclosure_url" :title="`${enclosureLabel}附件`">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <polygon points="6 4 20 12 6 20 6 4"></polygon>
          </svg>{{ enclosureLabel }}
        </span>
        <!-- meta 扩展插槽：宿主列表在时间戳后追加自己的徽标（如推荐流的实体评分）。
             插槽内容由宿主的 scoped 样式负责，本组件不感知其形态 -->
        <slot name="meta-extra" />
      </div>
      <!-- 标签 chip：最多直显 3 个，其余折叠为 +N -->
      <div class="feed-item-tags" v-if="article.tags && article.tags.length">
        <span
          v-for="t in article.tags.slice(0, 3)"
          :key="t.id"
          class="tag-chip"
          :style="{ '--tag-c': tagColorVar(t.color) }"
          :title="t.name"
          >{{ t.name }}</span
        >
        <span class="tag-chip tag-chip-more" v-if="article.tags.length > 3"
          >+{{ article.tags.length - 3 }}</span
        >
      </div>
    </div>
    <!-- 偏好按钮：默认仅当文章已有偏好标记时显示，鼠标悬停条目时展示；
         `showPrefActions` 打开后未标记的条目也渲染（悬停可见）——推荐流等
         "以筛选为准的智能列表"需要就地标记 like/skip，阅读视图不传本 prop 行为不变。
         图标与工具栏过滤器一致：心形 = 喜欢，划掉的眼睛 = 跳过（不看） -->
    <div class="article-item-actions" v-if="showPrefActions || article.user_preference !== null">
      <button
        class="pref-btn"
        :class="{ active: article.user_preference === 'like' }"
        data-pref="like"
        @click.stop="onPreferenceClick('like')"
        title="标记为喜欢"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <path d="M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z"></path>
        </svg>
      </button>
      <button
        class="pref-btn"
        :class="{ active: article.user_preference === 'skip' }"
        data-pref="skip"
        @click.stop="onPreferenceClick('skip')"
        title="标记为跳过（不看）"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19m-6.72-1.07a3 3 0 1 1-4.24-4.24"></path>
          <line x1="1" y1="1" x2="23" y2="23"></line>
        </svg>
      </button>
    </div>
    <div class="feed-item-thumb" v-if="thumb">
      <img :src="thumb" loading="lazy" alt="" />
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 文章列表条目（ArticleColumn 的列表行）
 *
 * # 职责
 * 渲染单篇文章的一行：未读圆点 + 标题 + 来源 / 时间 + 标签 chip + 缩略图。
 * 组件只回答「长什么样」与「被点了」，选中之后的副作用（标记已读、窄屏收起抽屉）
 * 由父组件处理——保持无状态，列表滚动重渲染才不会牵动全局。
 *
 * # 为什么独立成组件
 * 这段模板 + 样式此前占了 ArticleColumn 近三分之一：一次条目样式微调要在 1200 行里翻找。
 *
 * # 依赖的全局类（改名会静默失效）
 * - `.tag-chip` / `.tag-chip-more`：定义在 `styles.css`，三处列表共用；
 * - `.article-item` / `.feed-item-*`：被 `styles.css` 的窄屏规则
 *   `.feed-item, .article-item { padding; min-height }` 命中，类名不可改。
 */

import { computed } from 'vue'
import { useFeedsStore } from '@/stores/feeds'
import { tagColorVar } from '@/stores/tags'
import { formatDistance } from '@/utils/format'
import { getThumbnail } from '@/utils/articleThumb'
import type { Article } from '@/types'

const props = defineProps<{
  /** 要渲染的文章 */
  article: Article
  /** 是否为当前选中（正在阅读）的条目，决定高亮态 */
  active: boolean
  /** 偏好按钮是否对未标记条目也可见（悬停显形）。推荐流等宿主传 true */
  showPrefActions?: boolean
}>()

const emit = defineEmits<{
  /** 条目被点击：由父组件决定「标记已读 + 窄屏收起抽屉」 */
  (e: 'select', article: Article): void
  /** 用户点击偏好按钮 */
  (e: 'preference', articleId: number, preference: 'like' | 'skip'): void
}>()

const feedsStore = useFeedsStore()

/** 来源名称：订阅源列表里查不到时退回 `Feed {id}`，保证不出现空白来源 */
const feedName = computed<string>(() => {
  const feed = feedsStore.feeds.find((f) => f.id === props.article.feed_id)
  return feed ? feed.name : `Feed ${props.article.feed_id}`
})

/** 来源图标 URL（空串表示无图标，模板据此退回首字母兜底） */
const feedIcon = computed<string>(() => {
  const feed = feedsStore.feeds.find((f) => f.id === props.article.feed_id)
  return feed?.icon || ''
})

/** 缩略图 URL（空串表示该文无图，此时整个图片位不渲染） */
const thumb = computed<string>(() => getThumbnail(props.article))

/** 附件类型标签：有音频/视频附件时显示「音频」/「视频」徽标 */
const enclosureLabel = computed<string>(() => {
  const t = props.article.enclosure_type
  if (t && t.startsWith('video/')) return '视频'
  return '音频'
})

/**
 * 图标加载失败时隐藏 img，露出底下的首字母兜底
 *
 * @param e - img 的 error 事件
 * @returns 无返回值；直接改写当前元素的 display
 */
function hideBrokenIcon(e: Event) {
  ;(e.currentTarget as HTMLImageElement).style.display = 'none'
}

/**
 * 用户点击偏好按钮：向上派发事件，由父组件决定是否调用 store
 */
function onPreferenceClick(preference: 'like' | 'skip') {
  emit('preference', props.article.id, preference)
}
</script>

<style scoped>
.article-item {
  display: flex;
  align-items: center;
  /* 2026-11-29 密度收紧：gap 16→12、padding 12/16→10/12、外边距 6→4。
     同屏可见条目多约 20%，是"终端密度"最直接的来源；
     标题与 meta 的字号同步下调一档（见下方），保证收紧后不显拥挤。 */
  gap: var(--sp-3);
  padding: 10px var(--sp-3);
  margin: 0 4px 4px;
  cursor: pointer;
  transition: transform var(--dur) var(--ease);
  position: relative;
  /* z-index: 1 把条目抬到滑动胶囊（z-index: 0）之上，否则胶囊会盖住文字 */
  z-index: 1;
  /* 卡片化：圆角取代原先贯穿整行的 1px 分隔线 */
  border-radius: var(--r-md);
}
/* hover 底色已移除：改由 ArticleColumn 里的 hover 胶囊表达（与选中胶囊同几何）。
   连带移除原先的 translateY(-1px) 抬升：条目一旦位移，就与静止的胶囊错开，
   抬升表达的那点"质感"不值得换来 hover 与 active 不对齐。
   选中态的浮起卡面与左侧竖条也已移除，统一由紫罗兰胶囊表达。 */
.article-item:active { transform: scale(0.985); }
/* 未读标题 600 / 已读 400 + 次级色：字重差是"这条读没读过"的第一线索，
   也是唯一的非颜色线索（色弱用户靠它）；标题色是第二条。 */
.article-item.unread .feed-item-title { font-weight: 600; }
.article-item:not(.unread) .feed-item-title { color: var(--text-secondary); font-weight: 400; }

/* ── 行首未读标记：三版都删了，不要再加回来 ──
   ① 6px 圆点：在 40 行列表里形不成节奏，被判定"单薄"；
   ② 3px 跨色相渐变竖条：三段渐变落在 3px 宽的条上读作"边缘发亮"，
      且贴左缘又高又窄，会被读成"这条被选中了"；
   ③ 5px 实心圆点（第三版，本轮删除）：`position: absolute` 的包含块是
      `.feed-item-info` 而不是卡片，`left: 8px` 实际落在标题首字上（卡片
      padding-left 16 + 8 = 24，而标题文字从 16 起），`top: 50%` 又让它
      垂直居中于"标题 + 元信息"整块、比标题首行低约 10px——既压字又不对齐。
   共同问题：三条都是**颜色单线索**，与已有的字重差（600 / 400）重复；
   要让它有意义就得给标题留出独立缩进槽，而那个槽会白白吃掉窄栏宽度。
   结论：未读靠字重 + 标题色，行首不放任何东西。 */

.feed-item-info {
  flex: 1;
  min-width: 0;
}
.feed-item-title {
  /* 16 → 15（--fs-md）：密度收紧后必须同步降字号，否则两行标题会把行高撑回去。
     仍未读 / 已读的字重差保留，层级不靠字号而靠字重与色。 */
  font-size: var(--fs-md);
  color: var(--text-primary);
  font-weight: 500;
  line-height: 1.4;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.feed-item-meta {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  margin-top: 3px;
  /* min-width: 0：作为 flex 子项允许被压缩到内容以下，
     否则本行会反过来撑爆 .feed-item-info 的省略号布局 */
  min-width: 0;
}
/* 时间戳：整行的"数据列"。margin-left:auto 把它推到行右缘，
   与下方标签、上方标题形成一条固定的右对齐边缘——这是表格感的关键，
   此前它是紧跟来源的散排，右边缘参差。等宽栈保证 3月2日 / 12:05 / 昨天
   这类不同长度的时标从右侧往回读时长度稳定。 */
.article-time {
  flex-shrink: 0;
  white-space: nowrap;
  margin-left: auto;
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
  letter-spacing: -0.01em;
}
/* 来源名走中性三级灰：它每行都出现，曾用主色紫让"来源"比标题还抢眼；
   来源是定位信息不是行动召唤，回归灰色后紫色只留给选中态。 */
.feed-item-source {
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  gap: var(--sp-1);
  min-width: 0;
}
/* 附件徽标：音频/视频源标识，主色描边小胶囊，与来源/时间并列但不抢视觉 */
.enc-badge {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 1px var(--sp-1);
  font-size: var(--fs-xs);
  line-height: 1.4;
  color: var(--primary-text);
  background: color-mix(in srgb, var(--primary) 10%, transparent);
  border-radius: var(--r-sm);
  flex-shrink: 0;
  white-space: nowrap;
}
.enc-badge svg {
  width: 10px;
  height: 10px;
}
/* 列表项标签行：单行不换行，超出部分由 chip 自身的 max-width + 省略号收束，
   保证"有标签"与"无标签"的条目高度一致（换行会让列表节奏忽高忽低） */
.feed-item-tags {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  margin-top: var(--sp-05);
  overflow: hidden;
  min-width: 0;
}

/* 来源小 logo：14px 圆角方块，字母兜底 + 图标叠加 */
.source-logo {
  width: 14px;
  height: 14px;
  border-radius: 3px;
  background: var(--fill);
  color: var(--text-secondary);
  font-size: 9px;
  font-weight: 600;
  line-height: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  overflow: hidden;
  position: relative;
}
.source-letter { background: var(--fill); }
.source-logo-img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
/* 来源名过长时截断，避免把右侧的时间戳挤出卡片 */
.feed-item-meta span:first-child {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.feed-item-thumb {
  width: 52px;
  height: 52px;
  border-radius: var(--r-md);
  overflow: hidden;
  flex-shrink: 0;
  background: var(--fill);
  box-shadow: var(--ring-inset);
}
.feed-item-thumb img { width: 100%; height: 100%; object-fit: cover; display: block; }

/* 偏好按钮：仅当文章已有偏好标记时显示，鼠标悬停条目时展示 */
.article-item-actions {
  display: flex;
  gap: 2px;
  opacity: 0;
  transition: opacity var(--dur) var(--ease);
  flex-shrink: 0;
}

.article-item:hover .article-item-actions,
.article-item.active .article-item-actions {
  opacity: 1;
}

.pref-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  border-radius: var(--r-sm);
  background: transparent;
  cursor: pointer;
  color: var(--text-tertiary);
  transition: background var(--dur) var(--ease), border-color var(--dur) var(--ease), color var(--dur) var(--ease);
}

.pref-btn svg { width: 13px; height: 13px; }

.pref-btn:hover {
  background: var(--fill);
  color: var(--text-secondary);
}

/* 激活态区分：喜欢高亮主色（积极语义），跳过用中性灰（消极语义不抢眼）。
   data-pref 属性此前缺失导致 skip 分支从未生效，已在模板补上 */
.pref-btn.active {
  color: var(--primary-text);
  background: color-mix(in srgb, var(--primary) 12%, transparent);
}

.pref-btn.active[data-pref="skip"] {
  color: var(--text-secondary);
  background: var(--fill);
}
</style>
