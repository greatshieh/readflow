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
    @contextmenu.prevent="onContextMenu"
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
          <!-- 来源名必须单独成盒：文字若直接挂在 inline-flex 容器上会成为匿名 flex 项，
               `text-overflow: ellipsis` 对它无效，超宽时只能把半个字生生切掉
               （窄栏里出现过 "钛媒体: 引领未" 这种断在字中间的切缝）。 -->
          <span class="source-name">{{ feedName }}</span>
        </span>
        <span class="article-time">{{ formatDistance(article.published_at) }}</span>
        <!-- 附件徽标：只保留图形，不吃文字宽度。
             旧版是「▶ 音频」这样的图形 + 两个汉字，宽度约 40px——元信息行
             只有四项时，"音频/视频"四个字比来源名还金贵：窄栏里它正是把
             "华尔街见闻" 挤成 "华…" 的元凶之一。类型改由图形区分
             （三角=音频、摄像机=视频），文字说明移入 title 与 aria-label。 -->
        <span
          class="enc-badge"
          v-if="article.enclosure_url"
          :title="`${enclosureLabel}附件`"
          :aria-label="`${enclosureLabel}附件`"
        >
          <svg v-if="enclosureKind === 'video'" viewBox="0 0 24 24" aria-hidden="true">
            <rect x="1.5" y="6" width="14" height="12" rx="2.5" fill="currentColor" />
            <path d="M17 10.5 22.5 7v10L17 13.5z" fill="currentColor" />
          </svg>
          <svg v-else viewBox="0 0 24 24" aria-hidden="true">
            <path d="M8 4.8v14.4L20 12z" fill="currentColor" />
          </svg>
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
    <div
      class="article-item-actions"
      :class="{ 'is-overlay': overlayPrefActions }"
      v-if="showPrefActions || article.user_preference !== null"
    >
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
    <!-- 缩略图空位：仅推荐流这类"同一栏里图文混排"的列表需要。
         无图条目留出与缩略图等宽的空白，所有条目的文本右边界才对得齐——
         否则带图条目比不带图的窄 64px，末尾的时间/评分两行之间错位。 -->
    <div class="feed-item-thumb-slot" v-else-if="reserveThumb" aria-hidden="true"></div>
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
import { invoke } from '@tauri-apps/api/core'
import { useFeedsStore } from '@/stores/feeds'
import { useArticlesStore } from '@/stores/articles'
import { useToastStore } from '@/stores/toast'
import { useContextMenuStore } from '@/stores/contextMenu'
import { useModalStore } from '@/stores/modal'
import { tagColorVar } from '@/stores/tags'
import { formatDistance } from '@/utils/format'
import { getThumbnail } from '@/utils/articleThumb'
import { CTX_ICONS } from '@/utils/ctxIcons'
import type { Article } from '@/types'

const props = defineProps<{
  /** 要渲染的文章 */
  article: Article
  /** 是否为当前选中（正在阅读）的条目，决定高亮态 */
  active: boolean
  /** 偏好按钮是否对未标记条目也可见（悬停显形）。推荐流等宿主传 true */
  showPrefActions?: boolean
  /**
   * 无缩略图时是否留出缩略图空位（默认否）
   *
   * 只对"同一列表里图文混排"的宿主（推荐流）有意义：留空后所有条目文本宽度一致，
   * 末尾的时间戳与评分才会落在同一条竖线上。阅读列表不传，无图条目继续占满全宽。
   */
  reserveThumb?: boolean
  /**
   * 偏好按钮是否改为「悬浮层」压在缩略图位上（默认否）
   *
   * 默认形态下按钮常驻文档流，即便 opacity: 0 也占着 42px——推荐流窄栏里
   * 这 42px 直接把来源名挤成 "华…"。打开本开关后按钮绝对定位到右侧图位，
   * 不再参与宽度分配，正文拿回这 42px。
   */
  overlayPrefActions?: boolean
}>()

const emit = defineEmits<{
  /** 条目被点击：由父组件决定「标记已读 + 窄屏收起抽屉」 */
  (e: 'select', article: Article): void
  /** 用户点击偏好按钮 */
  (e: 'preference', articleId: number, preference: 'like' | 'skip'): void
}>()

const feedsStore = useFeedsStore()
const articlesStore = useArticlesStore()
const toastStore = useToastStore()
const ctxMenu = useContextMenuStore()
const modalStore = useModalStore()

/** 来源名称：用户自填的来源优先（手动收录），其次订阅源名
 *
 * 手动收录条目的归属源是「手动收录」，但用户常常填了更具体的来源
 * （「工信部公告」「某场访谈」）。那份自填值才是他要的信息，
 * 回退顺序写反就会让所有手动条目都显示成同一个「手动收录」。
 */
const feedName = computed<string>(() => {
  const own = (props.article.source_name || '').trim()
  if (own) return own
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

/** 附件类型标签：文字档，用于 title / aria-label（徽标本体只画图标） */
const enclosureLabel = computed<string>(() => {
  const t = props.article.enclosure_type
  if (t && t.startsWith('video/')) return '视频'
  return '音频'
})

/** 附件图形档：决定徽标画三角（音频）还是摄像机（视频） */
const enclosureKind = computed<'audio' | 'video'>(() =>
  enclosureLabel.value === '视频' ? 'video' : 'audio'
)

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

/**
 * 条目右键：弹出文章菜单
 *
 * # 为什么菜单里没有「打开」
 * 左键单击就是打开，菜单里再放一条只是多一行、多一种到达同一结果的方式。
 *
 * # 为什么没有「喜欢 / 不感兴趣」
 * 那是推荐流的反馈信号，只对推荐排序有意义。阅读列表里出现它，等于把
 * 「我现在想读什么」和「以后该给我推什么」两个动作混在一处。
 *
 * @param e - contextmenu 事件
 * @returns 无返回值
 */
function onContextMenu(e: MouseEvent) {
  const a = props.article
  const link = a.link || ''
  ctxMenu.open({
    scope: 'article',
    x: e.clientX,
    y: e.clientY,
    anchor: e.currentTarget as HTMLElement,
    items: [
      a.is_read
        ? { key: 'unread', label: '标为未读', icon: CTX_ICONS.unread }
        : { key: 'read', label: '标为已读', icon: CTX_ICONS.read },
      a.is_bookmarked
        ? { key: 'unbookmark', label: '取消收藏', icon: CTX_ICONS.bookmark }
        : { key: 'bookmark', label: '收藏', icon: CTX_ICONS.bookmark },
      { key: 'sep-1', separator: true },
      { key: 'copyTitle', label: '复制标题', icon: CTX_ICONS.copy },
      { key: 'copyLink', label: '复制链接', icon: CTX_ICONS.link, disabled: !link },
      {
        key: 'openBrowser',
        label: '在浏览器中打开',
        icon: CTX_ICONS.external,
        disabled: !link,
      },
      { key: 'sep-2', separator: true },
      // 放在最后并带分隔线：不可撤销的破坏性动作，不该紧挨着「标为已读」这种高频项
      { key: 'delete', label: '删除文章', icon: CTX_ICONS.trash, danger: true },
    ],
    actions: {
      read: () => articlesStore.setRead(a.id, true),
      unread: () => articlesStore.setRead(a.id, false),
      bookmark: async () => {
        await articlesStore.toggleBookmark(a.id)
        toastStore.show('已收藏')
      },
      unbookmark: async () => {
        await articlesStore.toggleBookmark(a.id)
        toastStore.show('已取消收藏')
      },
      copyTitle: async () => {
        await navigator.clipboard.writeText(a.title)
        toastStore.show('已复制标题')
      },
      copyLink: async () => {
        await navigator.clipboard.writeText(link)
        toastStore.show('已复制链接')
      },
      // 走 Rust 侧的 open_external：协议白名单在那边（只放行 http/https），
      // 前端直接调 window.open 会把任意字符串交给系统打开器
      openBrowser: () => invoke('open_external', { url: link }),
      delete: async () => {
        const ok = await modalStore.showConfirm({
          title: '删除文章',
          message:
            `将永久删除《${a.title}》，不可撤销。` +
            '已生成的报告与论点证据会保留标题快照，但无法再点回原文。',
        })
        if (!ok) return
        const done = await articlesStore.removeArticle(a.id)
        toastStore.show(done ? '已删除' : '删除失败')
      },
    },
  })
}
</script>

<style scoped>
.article-item {
  /* 缩略图边长：图片与"无图空位"共用，改一处即两处同时生效 */
  --thumb-w: 52px;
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
   选中态的浮起卡面与左侧竖条也已移除，统一由主色胶囊表达。 */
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
  /* 源名是元信息行里**唯一允许被压缩**的项：时间 / 徽标 / 评分都设了
     flex-shrink: 0，空间不够时由来源名让位。此前谁都没设收缩规则，
     浏览器按 flex 默认等比例压缩，最后一项评分被压到只剩一个字的宽度、
     "100分" 折成 "100" + "分" 两行（窄栏下稳定复现）。 */
  min-width: 0;
  flex: 0 1 auto;
}
/* 省略号必须落在文字自己的盒子里：见模板上的注释 */
.source-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 附件徽标：16px 方块，图标独占，与时间/评分一样不可压缩。
   16px 是刻意取的值——元信息行高 17px，徽标若撑到 18px 以上，带附件的那一行
   会比整列高出 1~2px，列表节奏就断在这里（旧版带文字时行高 19px，正在此列）。
   图形用填充而非描边：10px 尺寸下 1.75 的描边会糊成一团。 */
.enc-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: var(--r-sm);
  color: var(--primary-text);
  background: color-mix(in srgb, var(--primary) 10%, transparent);
  flex-shrink: 0;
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
/* 来源名过长时截断，避免把右侧的时间戳挤出卡片（现由 .source-name 承担，
   旧的 `span:first-child` 选择器只能作用在 flex 容器上，切字不切省略号，已删除）。 */

.feed-item-thumb {
  width: var(--thumb-w, 52px);
  height: var(--thumb-w, 52px);
  border-radius: var(--r-md);
  overflow: hidden;
  flex-shrink: 0;
  background: var(--fill);
  box-shadow: var(--ring-inset);
}
.feed-item-thumb img { width: 100%; height: 100%; object-fit: cover; display: block; }
/* 缩略图空位：与缩略图同宽同高占位，只吃宽度不画任何东西 */
.feed-item-thumb-slot {
  width: var(--thumb-w, 52px);
  flex-shrink: 0;
}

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

/* 悬浮层形态：压在图位正中，不吃宽度。
   两枚 22px 圆形按钮 + 4px 间距 = 48px，正好落在 52px 的缩略图/空位里——
   位置恒定在卡片右缘，所以有图与无图的行、悬停前后的行，按钮落点完全一致。
   深色半透明底 + 白色图标：压在任何缩略图上都读得清，也不需要给图片加遮罩。 */
.article-item-actions.is-overlay {
  position: absolute;
  right: var(--sp-3);
  top: 50%;
  transform: translateY(-50%);
  gap: var(--sp-1);
  z-index: 2;
}
.article-item-actions.is-overlay .pref-btn {
  width: 22px;
  height: 22px;
  border-radius: var(--r-pill);
  color: var(--tone-fg);
  background: color-mix(in srgb, #12121a 55%, transparent);
  backdrop-filter: blur(4px);
}
.article-item-actions.is-overlay .pref-btn:hover {
  background: color-mix(in srgb, #12121a 72%, transparent);
  color: var(--tone-fg);
}
/* 已标记态：在图位上改用实心主色表达，比淡底更醒目（淡底压在照片上看不清） */
.article-item-actions.is-overlay .pref-btn.active {
  color: var(--tone-fg);
  background: var(--primary-solid);
}
.article-item-actions.is-overlay .pref-btn.active[data-pref="skip"] {
  color: var(--tone-fg);
  background: color-mix(in srgb, #12121a 78%, transparent);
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
