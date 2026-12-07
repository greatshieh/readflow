<template>
  <!-- 侧边栏根容器：isOpen 仅在窄屏（配合 .open 样式）下产生抽屉效果，宽屏常驻显示 -->
  <aside class="feed-panel" :class="{ open: isOpen }">
    <!-- 订阅源搜索区：本地过滤用，不请求后端 -->
    <div class="feed-search-wrap">
      <div class="feed-search">
        <svg class="s-icon" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
          <circle cx="11" cy="11" r="8"></circle>
          <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
        </svg>
        <input type="text" placeholder="搜索订阅源..." v-model="searchQuery" />
      </div>
    </div>
    <!-- 订阅源列表：错误 / 加载中 / 空 三种状态互斥展示，正常时渲染过滤后的列表。
         加载中用骨架屏而非纯文字：占位块按真实 .feed-item 几何（28px 头像 + 标题行）铺排，
         加载完成切换时列表不跳版；空态与错误态复用全局 .state-block。

         SelectCapsule 是选中态的唯一视觉载体：条目自身只留极弱 hover 底色。
         它必须与条目同处 .feed-list 这个定位基准内，故作为列表容器的子节点渲染在条目之前。 -->
    <div class="feed-list" ref="feedListRef"
      :class="{ 'is-selecting': selectMode }"
      @mouseover="onListMouseOver"
      @mouseout="onListMouseOut"
    >
      <SelectCapsule ref="feedCapsule" variant="solid" :container="() => feedListRef" />
      <div v-if="feedsStore.feedError" class="state-block is-error">
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round">
          <circle cx="12" cy="12" r="10"></circle>
          <line x1="12" y1="8" x2="12" y2="12"></line>
          <line x1="12" y1="16" x2="12.01" y2="16"></line>
        </svg>
        <span>{{ feedsStore.feedError }}</span>
      </div>
      <div v-else-if="feedsStore.loading" class="skeleton-list" aria-hidden="true">
        <div v-for="i in 6" :key="i" class="skeleton-row">
          <span class="sk-avatar"></span>
          <span class="sk-lines">
            <span class="sk-line"></span>
            <span class="sk-line sk-line-short"></span>
          </span>
        </div>
      </div>
      <!-- 空态：只在"加载完成且确实没有订阅源"时出现。给品牌标志位做视觉锚点，
           配合下方「添加订阅」按钮形成"引导 → 操作"的阅读顺序。 -->
      <div v-else-if="feedsStore.feeds.length === 0" class="state-block">
        <span class="state-logo"><AppLogo :size="48" /></span>
        <span>还没有订阅源</span>
        <span class="state-hint">添加一个 RSS 地址开始订阅</span>
      </div>
      <!-- 文件夹分组：按 folder_id 把订阅源归入对应文件夹，无文件夹的归入"未分类"。
           每个分组可折叠（点击分组头），分组未读总数显示在分组头右侧。 -->
      <template v-for="group in groupedFeeds" :key="group.key">
        <!-- 文件夹分组：折叠结构外包一层 .folder-body（grid-template-rows: 1fr→0fr），
             高度动画无需测量真实内容高度即可生效；.folder-caret 点击时在该点分裂出水滴。 -->
        <div class="folder-group" :class="{ collapsed: collapsed.has(group.key) }" v-if="group.feeds.length">
          <div class="folder-head" @click="toggleFolder(group, $event)">
            <span class="folder-caret">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">
                <polyline points="6 9 12 15 18 9"></polyline>
              </svg>
            </span>
            <!-- 分组名单行截断（见 .folder-name 的 ellipsis）：title 让悬浮时能读到全称 -->
            <span class="folder-name" :title="folderLabel(group)">{{ folderLabel(group) }}</span>
            <span class="feed-item-count" v-if="group.unread > 0">{{ group.unread }}</span>
          </div>
          <div class="folder-body">
            <div>
            <FeedListItem
              v-for="feed in group.feeds"
              :key="feed.id"
              :feed="feed"
              :active="!selectMode && feedsStore.selectedFeed?.id === feed.id"
              :selectable="selectMode"
              :selected="selectedIds.has(feed.id)"
              :data-feed-id="feed.id"
              @select="selectFeed(feed)"
              @toggle="toggleSelect(feed.id)"
              @contextmenu="onFeedContextMenu(feed, $event)"
            />
            </div>
          </div>
        </div>
      </template>

      <!-- 标签分区：与「文件夹」并列的第二类整理维度。
           点击标签进入标签视图（所有源中带该标签的文章），再次点击退出。
           标签与订阅源是**互斥范围**，故选中标签时会清空源选择（见 selectTag）。
           搜索订阅源时隐藏，避免与"过滤订阅源"的搜索结果混在一起造成误读。 -->
      <div class="folder-group" :class="{ collapsed: tagSectionCollapsed }" v-if="!searchQuery.trim() && tagsStore.tags.length > 0">
        <div class="folder-head" @click="toggleTagSection">
          <span class="folder-caret">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="6 9 12 15 18 9"></polyline>
            </svg>
          </span>
          <span class="folder-name">标签</span>
        </div>
        <div class="folder-body">
          <div>
            <div
              v-for="tag in tagsStore.tags"
              :key="tag.id"
              class="tag-row"
              :class="{ active: articlesStore.tagFilterId === tag.id }"
              @click="onTagClick(tag.id)"
            >
              <span class="tag-row-dot" :style="{ background: tagColorVar(tag.color) }"></span>
              <span class="tag-row-name" :title="tag.name">{{ tag.name }}</span>
              <span class="feed-item-count" v-if="tag.article_count > 0">{{ tag.article_count }}</span>
            </div>
          </div>
        </div>
      </div>
    </div>
    <!-- 底部工具条（单行图标，替代原先 4 个整行按钮省出的 ~130px 纵向空间）：
         左侧「＋添加订阅」（打开 FeedAddModal：地址 + 可选标题 + 分组，忙碌态由弹窗 saving 自持）、
         「···更多」（新建文件夹 / 过滤规则 / 智能摘要 / 阅读洞察 / 批量管理，均为低频操作）；
         右侧「⟳刷新全部」，刷新进行中图标旋转并显示后端逐源广播的 n/m 进度。
         批量模式下整条替换为操作条（同一高度，切换时面板不跳）。 -->
    <div class="feed-toolbar">
      <template v-if="selectMode">
        <!-- 全选：三态（全选 / 部分 / 未选）由 SelectionBox 的 indeterminate 表达；
             范围是"当前可见"（受搜索过滤与折叠影响），避免选中看不见的行 -->
        <SelectionBox
          :checked="allVisibleSelected"
          :indeterminate="someVisibleSelected"
          label="全选当前可见的订阅源"
          @change="toggleSelectAll"
        />
        <span class="sel-count">{{ selectedIds.size }} 已选</span>
        <span class="tool-spacer"></span>
        <!-- 移动到文件夹：浮层复用「更多」菜单的面板样式，目标列表按文件夹动态生成 -->
        <div class="more-menu-wrap" ref="moveMenuRef">
          <button
            class="tool-btn"
            :class="{ active: showMoveMenu }"
            :disabled="selectedIds.size === 0"
            title="移动到文件夹"
            @click="toggleMoveMenu"
          >
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
              <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path>
            </svg>
          </button>
          <Teleport to="body">
            <div v-if="showMoveMenu" class="more-dropdown" ref="moveDropdownRef" :style="moveMenuStyle">
              <button class="dropdown-item" @click="applyBatchMove(0)">未分类</button>
              <button
                v-for="folder in feedsStore.folders"
                :key="folder.id"
                class="dropdown-item"
                @click="applyBatchMove(folder.id)"
              >
                {{ folder.name }}
              </button>
            </div>
          </Teleport>
        </div>
        <button
          class="tool-btn is-danger"
          :disabled="selectedIds.size === 0"
          title="删除所选订阅源"
          @click="batchDeleteSelected"
        >
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 6h18"></path>
            <path d="M8 6V4h8v2"></path>
            <path d="M19 6l-1 14H6L5 6"></path>
            <line x1="10" y1="11" x2="10" y2="17"></line>
            <line x1="14" y1="11" x2="14" y2="17"></line>
          </svg>
        </button>
        <button class="tool-btn tool-text" title="完成（Esc）" @click="exitSelectMode">完成</button>
      </template>
      <template v-else>
      <button class="tool-btn" @click="showCollect = true" title="收录材料（C）">
        <!-- 托盘向下箭头：与「添加订阅」的加号区分——那是"接一条源头进来"，
             这是"把手上的一份材料放进来"，方向相反，不该用同一个图标 -->
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
          <path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"></path>
          <polyline points="8 10 12 14 16 10"></polyline>
          <line x1="12" y1="4" x2="12" y2="14"></line>
        </svg>
      </button>
      <button class="tool-btn" @click="showAdd = true" title="添加订阅">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
          <line x1="12" y1="5" x2="12" y2="19"></line>
          <line x1="5" y1="12" x2="19" y2="12"></line>
        </svg>
      </button>
      <div class="more-menu-wrap" ref="moreMenuRef">
        <button
          class="tool-btn"
          :class="{ active: showMoreMenu }"
          @click="toggleMoreMenu"
          title="更多功能"
        >
          <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor">
            <circle cx="12" cy="5" r="2"></circle>
            <circle cx="12" cy="12" r="2"></circle>
            <circle cx="12" cy="19" r="2"></circle>
          </svg>
        </button>
        <!-- 「···」更多菜单：Teleport 到 body。
面板的 overflow:hidden 会裁掉向上溢出的浮层，而面板自身的
backdrop-filter 又使 position:fixed 退化为 absolute —— 两者叠加会
把菜单关在栏内，故必须移出该坐标系。
桌面化改版后本菜单只留"订阅源相关 + 低频阅读工具"：
五个空间的切换（今日 / 阅读 / 资料库 / 工作台 / 图谱）已上移到左侧 NavRail，
这里不再重复承载——同一个动作留两个入口必然漂移。 -->
        <Teleport to="body">
      <div v-if="showMoreMenu" class="more-dropdown" ref="dropdownRef" :style="dropdownStyle">
        <!-- 新建文件夹：低频结构整理操作，从整行按钮降级收进本菜单 -->
        <button class="dropdown-item" @click="showMoreMenu = false; createFolder()">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
            <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path>
          </svg>
          新建文件夹
        </button>
        <button class="dropdown-item" @click="showRules = true; showMoreMenu = false">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
            <polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"></polygon>
          </svg>
          过滤规则
        </button>
        <!-- 智能摘要：按关注实体分组看高分文章，属"挑着读"的低频入口 -->
        <button class="dropdown-item" @click="showDigest = true; showMoreMenu = false">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
            <path d="M12 2l2 6.1L20 10l-6 1.9L12 18l-2-6.1L4 10l6-1.9z"></path>
            <path d="M19 14l1 3 3 1-3 1-1 3-1-3-3-1 3-1z"></path>
          </svg>
          智能摘要
        </button>
        <!-- 阅读洞察：打开聚合看板（全库指标 + 阅读趋势），纯前端可视化 -->
        <button class="dropdown-item" @click="showInsights = true; showMoreMenu = false">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
            <line x1="4" y1="20" x2="4" y2="10"></line>
            <line x1="10" y1="20" x2="10" y2="4"></line>
            <line x1="16" y1="20" x2="16" y2="13"></line>
            <line x1="20" y1="20" x2="20" y2="8"></line>
          </svg>
          阅读洞察
        </button>
        <!-- 批量管理：多选删除 / 批量换文件夹。低频但危险，放在菜单最后，
             与上面的日常入口拉开距离，避免误点进选择模式 -->
        <button class="dropdown-item" @click="enterSelectMode">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 11l3 3L22 4"></path>
            <path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"></path>
          </svg>
          批量管理订阅源
        </button>
      </div>
        </Teleport>
      </div>
      <span class="tool-spacer"></span>
      <button class="tool-btn" :class="{ refreshing: refreshing }" @click="refreshFeeds" title="刷新全部订阅源">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
          <polyline points="23 4 23 10 17 10"></polyline>
          <path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path>
        </svg>
        <span v-if="progressText" class="refresh-progress">{{ progressText.trim() }}</span>
      </button>
      </template>
    </div>

    <!-- 订阅源管理弹窗：改名、重新归类、更换文件夹、修改链接、删除。
         由右键菜单的「编辑订阅…」打开（managingFeed 非空即为打开态）；
         遮罩 / Esc / 焦点陷阱 / 滚动锁由 BaseModal 提供，表单与删除确认在组件内自持。 -->
    <FeedManageModal :feed="managingFeed" @close="closeManage" />

    <!-- 添加订阅弹窗：地址 + 可选标题 + 分组（showAdd 为 true 即打开） -->
    <FeedAddModal :open="showAdd" @close="showAdd = false" />

    <!-- 收录材料弹窗：粘贴文本建一条文章（showCollect 为 true 即打开）。
         收录成功后的副作用（未读数、当前列表、可点「查看」的提示）由本组件
         编排——只有这里知道"用户此刻在看哪个源"。 -->
    <ManualCollectModal :open="showCollect" @close="showCollect = false" @saved="onCollected" />

    <!-- 过滤规则管理弹窗：由底部「过滤规则」按钮打开 -->
    <RulesModal :open="showRules" @close="showRules = false" />
    <!-- 智能摘要弹窗：由「更多 → 智能摘要」打开，点击其中的文章直接跳去阅读 -->
    <DigestModal
      :open="showDigest"
      @close="showDigest = false"
      @select-article="openArticleFromDigest"
    />
    <!-- 阅读洞察看板：由「更多 → 阅读洞察」打开 -->
    <InsightsModal :open="showInsights" @close="showInsights = false" />
  </aside>
</template>

<script setup lang="ts">
/**
 * 订阅源侧边栏组件
 *
 * # 职责
 * 左侧常驻（窄屏为抽屉）的订阅源面板，负责：
 * 1. 展示订阅源列表，并支持按名称本地过滤；
 * 2. 呈现每个源的未读数、选中态与加载 / 错误 / 空三种状态；
 * 3. 提供"添加订阅"与"刷新全部订阅源"两个写入入口；
 * 4. 弹窗编排：添加订阅（FeedAddModal）/ 管理订阅源（FeedManageModal）/ 过滤规则 /
 *    智能摘要 / 阅读洞察。视图切换不在这里——那是 NavRail 的事。
 *
 * # 在整体布局中的位置
 * 由 App.vue 作为 `.app` 的第一个子节点渲染，位于 `.main`（标题栏 + 工具栏 + 时间线）左侧；
 * 通过 `padding-top: var(--tb-h)` 为固定定位的 TitleBar 让出顶部空间。
 *
 * # 与 Pinia store 的关系
 * 数据源头是 `useFeedsStore()`：
 * - 列表、加载态、错误全部读 `feedsStore.feeds / loading / error`，
 *   这些字段由 store 内部 `invoke('feeds_list')` 等 Tauri command 填充；
 * - 选中态以 `feedsStore.selectedFeed` 为唯一事实来源，ArticleColumn 通过 watch 它来加载文章，
 *   因此这里是"改 store 即驱动全局"的入口；
 * - 写操作（添加订阅 / refreshFeeds）全部委托弹窗组件或 store，本组件只负责入口与反馈。
 *
 * # 跨组件通信
 * 除 store 外，还用 window 自定义事件与兄弟组件协作：
 * - 监听 `toggle-feed-panel`（由标题栏的菜单按钮派发）来开合抽屉。
 * 选中订阅源不再派发事件：选中态直接写入 feedsStore.selectedFeed，
 * 由 ArticleColumn 通过 watch 被动响应，无需事件广播。
 */

import { ref, computed, onMounted, onUnmounted, watch, nextTick } from 'vue'
import { useFeedsStore } from '@/stores/feeds'
import { useArticlesStore } from '@/stores/articles'
import { useTagsStore, tagColorVar } from '@/stores/tags'
import { useModalStore } from '@/stores/modal'
import { useToastStore } from '@/stores/toast'
import { useUiStore } from '@/stores/ui'
import RulesModal from './RulesModal.vue'
import DigestModal from './DigestModal.vue'
import InsightsModal from './InsightsModal.vue'
import FeedListItem from './FeedListItem.vue'
import FeedAddModal from './FeedAddModal.vue'
import ManualCollectModal from './ManualCollectModal.vue'
import FeedManageModal from './FeedManageModal.vue'
import type { ContextMenuItem } from './ContextMenu.vue'
import { useContextMenuStore } from '@/stores/contextMenu'
import { CTX_ICONS } from '@/utils/ctxIcons'
import { isManualFeedUrl } from '@/utils/manualFeed'
import SelectCapsule from './SelectCapsule.vue'
import SelectionBox from './SelectionBox.vue'
import AppLogo from './AppLogo.vue'
import type { Article, Feed, Folder } from '@/types'

/**
 * 抽屉是否展开
 *
 * 仅用于窄屏（<=768px）下的开合动画；宽屏侧边栏常驻，该值不影响样式表现。
 */
const isOpen = ref(false)

/**
 * 更多菜单是否展开
 *
 * 点击「更多」按钮切换开合；点击外部区域或菜单内任意一项时自动收起。
 */
const showMoreMenu = ref(false)
/** 更多菜单根元素（用于计算下拉位置，预留扩展） */
const moreMenuRef = ref<HTMLElement | null>(null)
/** 菜单本体（Teleport 到 body，故需单独一个 ref） */
const dropdownRef = ref<HTMLElement | null>(null)
/**
 * 菜单的定位样式：由触发按钮的位置实时算出
 *
 * Teleport 之后菜单脱离了面板的坐标系，必须自己算"该出现在哪"。
 * 用视口坐标（fixed 的参照系）并减去菜单自身尺寸，即可让它贴在按钮上方。
 */
const dropdownStyle = ref<Record<string, string>>({})

/**
 * 过滤规则弹窗是否打开
 *
 * 由「更多」菜单中的「过滤规则」项置 true，弹窗关闭时复位为 false。
 */
const showRules = ref(false)

/**
 * 智能摘要弹窗是否打开
 *
 * 由「更多」菜单中的「智能摘要」项置 true，弹窗关闭时复位为 false。
 */
const showDigest = ref(false)

/**
 * 阅读洞察看板弹窗开关
 *
 * 由「更多」菜单中的「阅读洞察」项置 true，弹窗关闭时复位为 false。
 */
const showInsights = ref(false)

/**
 * 订阅源过滤关键字（输入框 v-model）
 *
 * 过滤在前端内存里完成：订阅源数量通常只有几十个，
 * 没必要为一次输入去 invoke 后端，也能保证输入即时响应。
 */
const searchQuery = ref('')

/**
 * 是否正在刷新
 *
 * 独立于 store 的 refreshing 字段，是因为本组件需要在刷新期间给图标加旋转动画，
 * 而动画状态属于纯 UI 反馈，放在组件内最直观。
 */
const refreshing = ref(false)

/**
 * 当前正在管理的订阅源（管理弹窗的数据来源）
 *
 * 为 null 时弹窗关闭（BaseModal 隐藏面板）；名称 / 链接 / 文件夹的可编辑副本
 * 由 FeedManageModal 自持并在打开时回填，这样"取消"不会污染原始数据。
 */
const managingFeed = ref<Feed | null>(null)

/**
 * 订阅源 store 实例
 *
 * 所有订阅源数据与该组件对数据的写操作都经由它完成，
 * 组件自身不持有任何 feeds 副本，避免出现两份不一致的列表。
 */
const feedsStore = useFeedsStore()
/** 全局弹窗 store 实例：用于替代原生 confirm/prompt/alert */
const modalStore = useModalStore()
/** UI 状态 store：实体关系图菜单项要切主屏视图 */
const uiStore = useUiStore()
/** 轻提示 store：收录成功后给一条带「查看」的提示（不打断、可直达） */
const toastStore = useToastStore()

/**
 * 文章 store 实例
 *
 * 仅用于「智能摘要」里点击文章后把选中态交给正文栏——本面板不渲染任何文章列表，
 * 因此不持有其它文章数据，避免侧边栏跟着列表一起重渲染。
 */
const articlesStore = useArticlesStore()

/**
 * 标签 store 实例
 *
 * 侧边栏只消费标签目录（名称 / 颜色 / 文章数）并把选中态写进 articlesStore，
 * 标签本身的增删改在正文页的打标面板里完成，本面板不重复提供入口。
 */
const tagsStore = useTagsStore()

/** 标签分区是否折叠（与文件夹分组同一交互范式） */
const tagSectionCollapsed = ref(false)

/** 订阅源列表容器（滑动胶囊与水滴的定位基准） */
const feedListRef = ref<HTMLElement | null>(null)
/** 选中胶囊组件实例：负责把胶囊滑到当前选中的订阅源 */
const feedCapsule = ref<InstanceType<typeof SelectCapsule> | null>(null)

// ─── 批量管理（多选删除 / 批量换文件夹）────────────────────────────────────

/**
 * 是否处于批量选择模式
 *
 * 模式期间行语义整体改变：点击是勾选、右键菜单禁用、底部工具条换成操作条。
 * 这是"一个模式、一处开关"，避免每行各带一个勾选框让日常阅读界面变吵。
 */
const selectMode = ref(false)

/**
 * 已勾选的订阅源 ID
 *
 * 用 Set 而非数组：勾选/取消是高频的成员判断与增删，且整体替换才能触发响应式
 * （Set 的原地 mutate 不会被 Vue 追踪）。
 */
const selectedIds = ref<Set<number>>(new Set())

/** 移动目标浮层是否展开 */
const showMoveMenu = ref(false)
/** 移动按钮容器（定位基准） */
const moveMenuRef = ref<HTMLElement | null>(null)
/** 移动浮层本体（Teleport 到 body，需单独 ref 做外部点击判断） */
const moveDropdownRef = ref<HTMLElement | null>(null)
/** 移动浮层的定位样式（与「更多」菜单同一套算法） */
const moveMenuStyle = ref<Record<string, string>>({})

/** 进入批量模式：清空上次选择，收起「更多」菜单与 hover 胶囊 */
function enterSelectMode() {
  showMoreMenu.value = false
  selectMode.value = true
  selectedIds.value = new Set()
  feedCapsule.value?.hover(null)
}

/**
 * 退出批量模式
 *
 * 刻意不保留选择：下次进入是新的选择任务，沿用上次的勾选会让人在
 * 不知道已选中什么的情况下按删除。
 */
function exitSelectMode() {
  selectMode.value = false
  selectedIds.value = new Set()
  showMoveMenu.value = false
}

/**
 * 当前可见的订阅源
 *
 * "全选"只覆盖这部分：搜索过滤与折叠分组都会让一部分行看不见，
 * 把它们一起勾上等于让用户在看不见的地方做删除决定。
 *
 * @returns 未折叠分组内的订阅源列表
 */
const visibleFeeds = computed<Feed[]>(() =>
  groupedFeeds.value
    .filter((g) => !collapsed.value.has(g.key))
    .flatMap((g) => g.feeds),
)

/** 可见行是否全被勾选（空列表时为 false，避免"0 选中"显示成全选） */
const allVisibleSelected = computed(
  () => visibleFeeds.value.length > 0 && visibleFeeds.value.every((f) => selectedIds.value.has(f.id)),
)

/** 可见行是否有勾选（全选按钮的 indeterminate 态） */
const someVisibleSelected = computed(() =>
  visibleFeeds.value.some((f) => selectedIds.value.has(f.id)),
)

/**
 * 勾选 / 取消勾选单个订阅源
 *
 * @param id - 订阅源 ID
 */
function toggleSelect(id: number) {
  const next = new Set(selectedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selectedIds.value = next
}

/**
 * 全选 / 取消全选可见行
 *
 * 已全选时点一下是"清空"，部分选中时点一下是"补齐"——与三态全选框的通行语义一致。
 */
function toggleSelectAll() {
  if (allVisibleSelected.value) {
    selectedIds.value = new Set()
    return
  }
  selectedIds.value = new Set(visibleFeeds.value.map((f) => f.id))
}

/** 展开 / 收起移动目标浮层（打开时按按钮位置定位） */
async function toggleMoveMenu() {
  showMoveMenu.value = !showMoveMenu.value
  if (!showMoveMenu.value) return
  const btn = moveMenuRef.value?.querySelector('button')
  if (!btn) return
  const r = btn.getBoundingClientRect()
  // 与「更多」菜单同一条规则：贴在按钮上方、左对齐（按钮靠近面板左缘）
  moveMenuStyle.value = { left: `${r.left}px`, top: `${r.top}px` }
}

/**
 * 批量移动到文件夹
 *
 * @param folderId - 目标文件夹 ID（0 = 未分类）
 */
async function applyBatchMove(folderId: number) {
  const ids = [...selectedIds.value]
  showMoveMenu.value = false
  if (ids.length === 0) return
  try {
    await feedsStore.batchMoveFeeds(ids, folderId)
    exitSelectMode()
  } catch (e) {
    await modalStore.showAlert({
      title: '移动失败',
      message: e instanceof Error ? e.message : String(e),
    })
  }
}

/**
 * 批量删除所选订阅源
 *
 * 与单条删除不同，这里**必须有确认框**：多选删除没有撤销窗口（见
 * feedsStore.batchUnsubscribeFeeds 的说明），确认是唯一的拦截点。
 * 文案要写清连带清除的范围——订阅源删除会级联删掉其全部文章与阅读记录。
 */
async function batchDeleteSelected() {
  const ids = [...selectedIds.value]
  if (ids.length === 0) return
  const ok = await modalStore.showConfirm({
    title: '删除订阅源',
    message: `将删除 ${ids.length} 个订阅源，及其全部文章、书签与阅读记录。\n此操作不可撤销。`,
  })
  if (!ok) return
  try {
    await feedsStore.batchUnsubscribeFeeds(ids)
    exitSelectMode()
  } catch (e) {
    await modalStore.showAlert({
      title: '删除失败',
      message: e instanceof Error ? e.message : String(e),
    })
  }
}

/**
 * 批量模式下的 Esc 退出
 *
 * 挂在 document 上而非面板节点：模式内点击可能落在面板外的正文区，
 * 焦点不在行上，只有文档级监听才能保证 Esc 始终可用。
 *
 * 弹窗打开时让行：用户按 Esc 的意图多半是关确认框，若同时退出模式，
 * 「取消删除」会连带把勾选也清掉。
 *
 * @param e - 键盘事件
 */
function onDocKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (!selectMode.value) return
  if (document.querySelector('.overlay.show')) return
  e.preventDefault()
  if (showMoveMenu.value) {
    showMoveMenu.value = false
    return
  }
  exitSelectMode()
}

/**
 * 在折叠按钮处播放水滴分裂
 *
 * 折叠是本组件唯一使用水滴动效的地方：点击时从按钮中分裂两枚小珠坠落淡出，
 * 与折叠/展开的高度动画同步发生。刻意保持"全文只此一处"——水滴用在多处会变成噱头，
 * 抢走内容注意力。
 *
 * @param e - 点击事件的 MouseEvent，用于取被点击的具体按钮（多分组共用同一个 ref 数组）
 * @returns 无返回值
 */
function playDropSplit(e: MouseEvent) {
  const caret = e.currentTarget as HTMLElement | null
  if (!caret) return
  for (let i = 0; i < 2; i++) {
    const drop = document.createElement('span')
    drop.className = 'folder-drop'
    // 左右各偏一点并给随机量，避免两次点击的轨迹完全相同而显得机械
    drop.style.setProperty('--dx', `${(i === 0 ? -1 : 1) * (7 + Math.random() * 5)}px`)
    drop.style.setProperty('--dy', `${9 + Math.random() * 7}px`)
    drop.addEventListener('animationend', () => drop.remove())
    caret.appendChild(drop)
  }
}

/**
 * 把选中胶囊滑到当前选中的订阅源
 *
 * 胶囊测的是条目几何，而分组折叠 / 筛选搜索都会让条目重排，故这三处都要重新同步。
 * `noTransition` 用于这些"布局已变、位置直接跳过去"的场景——只有用户主动点击
 * 才需要看到滑动。
 *
 * 查询同时涵盖 `.feed-item.active` 与 `.tag-row.active`：标签视图与订阅源视图
 * 是互斥范围，但两者共用这一个面板，胶囊必须跟着当前生效的那类走。
 *
 * @param noTransition - 是否跳过过渡直接落位
 * @returns 无返回值
 */
/**
 * 把选中胶囊同步到当前选中的订阅源
 *
 * @param sliding - true 表示这是一次用户主动点击，胶囊**滑动**过去（0.26s）。
 *   默认 false：布局变化远比点击频繁（折叠、换范围、搜索都会触发），
 *   那些场景下若带过渡，会看到胶囊从旧位置慢慢飞过来，像卡顿。
 * @returns 无返回值
 */
function syncCapsule(sliding = false) {
  const list = feedListRef.value
  const capsule = feedCapsule.value
  if (!list || !capsule) return
  const active = list.querySelector<HTMLElement>('.feed-item.active, .tag-row.active')
  capsule.sync(active, sliding)
}

/**
 * 指针移动时把 hover 胶囊跟到所在条目上
 *
 * 用事件委托而非逐条绑定：条目列表会随折叠 / 筛选重排，逐条绑定需要反复解绑重绑。
 * 捕获 `mouseover`（会冒泡）而非 `mouseenter`（不冒泡，无法委托）。
 *
 * @param e - 鼠标事件
 * @returns 无返回值
 */
function onListMouseOver(e: MouseEvent) {
  const list = feedListRef.value
  const capsule = feedCapsule.value
  if (!list || !capsule) return
  // 批量模式不跟手：整行此刻的语义是"勾选"，再叠一层 hover 胶囊会让
  // 用户以为点击是"打开"（日常行为），与勾选框形成两套互相干扰的反馈
  if (selectMode.value) return
  const item = (e.target as HTMLElement | null)?.closest<HTMLElement>('.feed-item, .tag-row')
  capsule.hover(item ?? null)
}

/**
 * 指针离开列表时隐藏 hover 胶囊
 *
 * 必须处理：若只在 mouseover 里维护，指针从列表移到面板空白处后，胶囊会
 * 停在最后一项上不消失。
 *
 * @param e - 鼠标事件；用 relatedTarget 判断是真的离开，还是在列表内部移动
 * @returns 无返回值
 */
function onListMouseOut(e: MouseEvent) {
  const list = feedListRef.value
  const capsule = feedCapsule.value
  if (!list || !capsule) return
  // relatedTarget 非空说明只是移到了列表内部的另一个条目上，交给 mouseover 处理
  const to = e.relatedTarget as Node | null
  if (to && list.contains(to)) return
  capsule.hover(null)
}

/**
 * 折叠 / 展开某个文件夹分组
 *
 * 从「v-show 隐藏条目」改为「grid-template-rows 1fr→0fr 的高度动画」，故不再需要
 * 整体替换 collapsed 集合来触发渲染——但 Set 的原地 mutate 不会被 Vue 追踪到，
 * 仍必须整体替换一次才能让折叠态与高度动画生效。展开 / 折叠互为逆过程，复用同一条声明。
 *
 * @param group - 被切换的分组
 * @param e - 点击事件（用于播放水滴）
 * @returns 无返回值；副作用为翻转该分组的折叠态并重算胶囊位置
 */
function toggleFolder(group: { key: string }, e: MouseEvent) {
  playDropSplit(e)
  const next = new Set(collapsed.value)
  if (next.has(group.key)) next.delete(group.key)
  else next.add(group.key)
  collapsed.value = next
  // 等高度动画的样式落位后再同步胶囊，否则测到的还是动画开始前的几何
  void nextTick(() => syncCapsule())
}

/**
 * 折叠 / 展开标签分区
 *
 * 与文件夹分组同一套结构与动效，只是持久化位置不同（本地 state 而非 collapsed 集合）。
 *
 * @param e - 点击事件（用于播放水滴）
 * @returns 无返回值
 */
function toggleTagSection(e: MouseEvent) {
  playDropSplit(e)
  tagSectionCollapsed.value = !tagSectionCollapsed.value
  void nextTick(() => syncCapsule())
}

/**
 * 刷新进度文案（如 " 3/31"；无进度时为空串）
 *
 * 数据来自后端逐源广播的 `refresh-progress` 事件（经 `feedsStore.refreshProgress` 暴露），
 * 让用户在整轮刷新进行中就能看到"刷到第几个源"；用 computed 派生可保证
 * 进度消失（store 复位为 null）时按钮文案自动回到纯"刷新"二字。
 */
const progressText = computed(() => {
  const p = feedsStore.refreshProgress
  return p ? ` ${p.done}/${p.total}` : ''
})

/**
 * 按关键字过滤后的订阅源列表
 *
 * 大小写不敏感匹配 `feed.name`；无关键字时直接返回 store 中的原始数组引用，
 * 这样零输入场景不会产生额外拷贝，且 store 更新后能立即反映到视图。
 *
 * @returns 过滤后的 Feed 数组；无关键字时为 feedsStore.feeds 本身
 */
const filteredFeeds = computed(() => {
  // 「手动收录」是伪源：文章归属它，但它不是一条订阅。出现在订阅树里会有两个后果——
  // 用户以为自己订了什么东西、右键菜单允许把它删掉（删了就级联删掉所有手动条目）。
  // 过滤放在最外层：分组、未读汇总、全选、批量移动都以本 computed 为源，一处过滤全链路生效。
  const visible = feedsStore.feeds.filter((f: Feed) => !isManualFeedUrl(f.url))
  if (searchQuery.value) {
    return visible.filter((f: Feed) => f.name.toLowerCase().includes(searchQuery.value.toLowerCase()))
  }
  return visible
})

/**
 * 折叠的文件夹分组集合
 *
 * 记录当前被折叠的分组 key（'f<id>' 表示文件夹，'uncat' 表示未分类），
 * 渲染时据此隐藏其下订阅源。用 Set 保存，折叠切换时整体替换以触发响应式。
 */
const collapsed = ref<Set<string>>(new Set())

/**
 * 按文件夹分组的订阅源结构（用于侧边栏分组渲染）
 *
 * 在 `filteredFeeds`（已按名称过滤）之上做分组：每个文件夹一组，无文件夹的归入"未分类"组；
 * 同时计算每个分组的未读总数，供分组头角标显示。分组顺序跟随 `feedsStore.folders`。
 *
 * @returns 分组数组，每项含唯一 key、文件夹对象（未分类为 null）、该组订阅源列表与未读总数
 */
const groupedFeeds = computed(() => {
  const feeds = filteredFeeds.value
  const groups: { key: string; folder: Folder | null; feeds: Feed[]; unread: number }[] = []
  for (const folder of feedsStore.folders) {
    const fs = feeds.filter((f: Feed) => f.folder_id === folder.id)
    groups.push({
      key: 'f' + folder.id,
      folder,
      feeds: fs,
      unread: fs.reduce((s: number, f: Feed) => s + (f.unread_count || 0), 0)
    })
  }
  // 未归入任何文件夹（folder_id 为 0 或指向已删除文件夹）的源，统一进入"未分类"组
  const unc = feeds.filter((f: Feed) => !f.folder_id)
  if (unc.length) {
    groups.push({
      key: 'uncat',
      folder: null,
      feeds: unc,
      unread: unc.reduce((s: number, f: Feed) => s + (f.unread_count || 0), 0)
    })
  }
  return groups
})

/**
 * 取文件夹分组的显示名
 *
 * 分组头里既要渲染文本、又要作为 `title`（悬浮显示全称）的取值，两处若各写一遍
 * 三元表达式，改文案时极易漏改其中一处，故收敛成单一来源。
 *
 * @param group - 分组对象；`folder` 为 null 表示"未分类"组
 * @returns 文件夹名，未分类时返回"未分类"
 */
function folderLabel(group: { folder: Folder | null }): string {
  return group.folder ? group.folder.name : '未分类'
}

/**
 * 刷新全部订阅源
 *
 * 委托 feedsStore.refreshFeeds()（内部 `invoke('feeds_refresh')` 拉取新文章并重载列表）。
 * 用 try/finally 包裹是为了：即便刷新失败或 store 内部已吞掉异常，
 * 图标的旋转动画也必须停止，否则会一直停留在 refreshing 态。
 * 失败原因由 store 写入 `refreshError`，这里显式弹一次——后端会拒掉与定时刷新
 * 重叠的请求（"已有刷新任务在进行中"），不提示的话用户只会觉得"点了没反应"。
 *
 * @returns 无返回值（Promise 在完成时 resolve）
 * @副作用 置位 refreshing 驱动动画；store 刷新成功后 feeds 列表与各源未读数会被更新
 */
async function refreshFeeds() {
  refreshing.value = true
  try {
    await feedsStore.refreshFeeds()
    if (feedsStore.refreshError) {
      await modalStore.showAlert({ title: '刷新订阅源', message: feedsStore.refreshError })
    }
  } catch (e) {
    console.error('Failed to refresh:', e)
  } finally {
    refreshing.value = false
  }
}

/**
 * 选中某个订阅源
 *
 * 先把选中态写入 store（ArticleColumn 的 watch 会据此 `invoke('articles_list')` 加载文章），
 * 再关闭窄屏抽屉让出正文区域。同时 fire-and-forget 触发一次静默自动刷新
 * （内部 5 分钟节流、全量刷新进行中跳过，见 feedsStore.autoRefreshOnSelect），
 * 让"点开一个源就看到它的最新文章"成为默认行为。
 *
 * @param feed - 被点击的订阅源对象
 * @returns 无返回值
 * @副作用 修改 feedsStore.selectedFeed；可能触发一次后台单源刷新；翻转 isOpen
 */
function selectFeed(feed: Feed) {
  // 标签与订阅源互斥：选源即退出标签视图，否则两个范围同时生效会让列表少掉一半内容
  articlesStore.setTagFilter(null)
  // 桌面应用的空间语义：订阅栏是"阅读"的上下文，点任何一个源都意味着
  // "我要去读它"——若当前停在今日 / 研究 / 行情等工作台视图，先回到文章阅读，
  // 让中栏与正文立即可见。用户不需要先找到 NavRail 的「阅读」再点源。
  if (uiStore.mainView !== 'articles') uiStore.setMainView('articles')
  feedsStore.selectFeed(feed)
  // 刻意不 await：刷新是后台动作，选中的界面反馈（列表切换 / 抽屉收起）不能等它
  void feedsStore.autoRefreshOnSelect(feed.id)
  isOpen.value = false
  // 用户主动点击 → 胶囊逐格滑动过去。
  // 同时置标记：selectedFeed 变化会触发下面的 watch，而那条路径传的是"瞬时"，
  // 若不避开就会 cancelWalk() 把刚开始的逐格掐断（表现为"点了还是瞬移"）。
  // 胶囊同步统一交给下面的 watch（选中态的唯一监听点）：此处若自行同步，
  //读到的可能还是上一次的选中项，高亮会滞后一次点击。
  clickedRecently = true
}

/**
 * 点击后短期为真：**只用于决定动效，不用于跳过同步**
 *
 * 用户点击要"滑过去"，而折叠、命令面板跳转等变化只需瞬时落位。
 * watch 消费后立即复位，故不会把后续的真实变化误判为点击。
 *
 * 曾经的坑：早先用它让 watch **直接 return 跳过**，而点击回调里又自行同步——
 * 两边正好互换（点击回调早于 store 的 await、读到旧值），导致高亮滞后一次。
 * 现改为「只有 watch 一条路径 + 标记只决定动效」，选中态与胶囊永远同源。
 */
let clickedRecently = false

/**
 * 选中 / 取消选中一个标签（进入或退出标签视图）
 *
 * 再次点击当前标签即退出（回到"全部文章"），与「仅未读 / 书签」的开关式交互一致，
 * 避免用户只能靠顶部的 × 才能退出。
 *
 * @param tagId - 标签 ID
 * @returns 无返回值；副作用为清空源选择并更新 articlesStore.tagFilterId
 */
function selectTag(tagId: number) {
  if (articlesStore.tagFilterId === tagId) {
    articlesStore.setTagFilter(null)
  } else {
    // 先退出源选择再设标签：顺序反了会先触发一次"源 + 旧标签"的中间态加载
    feedsStore.clearSelectedFeed()
    articlesStore.setTagFilter(tagId)
  }
  // 与 selectFeed 同一语义：点标签也是"我要去读这一类"，先回文章阅读（见彼处注释）
  if (uiStore.mainView !== 'articles') uiStore.setMainView('articles')
  isOpen.value = false
  // 与选订阅源同处理：标签行也是胶囊指示的对象，点击同样要滑过去。
  // 只登记意图，胶囊同步由 watch 统一完成（见 selectFeed 处的说明）。
  clickedRecently = true
}

/**
 * 点击标签行
 *
 * 批量模式下不切换标签视图：模式内的操作对象是订阅源，点标签会跳去另一套
 * 文章范围，勾好的选择还在但列表已经换了一批内容，看起来像"选择丢了"。
 *
 * @param tagId - 标签 ID
 */
function onTagClick(tagId: number) {
  if (selectMode.value) return
  selectTag(tagId)
}

/**
 * 添加订阅弹窗是否打开
 *
 * 弹窗自身的忙碌态（探测 RSSHub 实例可能数秒）由 FeedAddModal 的 saving 自持，
 * 宿主只负责开关；表单状态也在弹窗内，「取消」直接丢弃副本。
 */
const showAdd = ref(false)

/**
 * 收录材料弹窗是否打开
 *
 * 与 `showAdd` 同构：宿主只管开关，表单与忙碌态在弹窗内自持。
 */
const showCollect = ref(false)

/**
 * 新建文件夹
 *
 * 用全局 prompt modal 收集名称后交给 feedsStore.createFolder()（内部 `invoke('folders_create')`
 * 并 reload 文件夹列表）。名称缺省时不创建，直接返回。
 *
 * @returns 无返回值；可能新增一个文件夹并刷新侧边栏分组
 */
async function createFolder() {
  const name = await modalStore.showPrompt({
    title: '新建文件夹',
    message: '请输入文件夹名称：',
  })
  if (name && name.trim()) {
    feedsStore.createFolder(name.trim())
  }
}

/**
 * 从智能摘要里打开一篇文章
 *
 * 直接委托 `articlesStore.selectArticle`（按 id 取回详情并标记已读），
 * 刻意**不**顺带切换订阅源：文章可能来自任意源，而切源会连带重置文章列表与排序，
 * 用户只是想读这一篇，不该看到中间那栏被换掉。
 *
 * @param article - 智能摘要中被点击的文章
 * @returns 无返回值；副作用为更新选中态，正文栏随即渲染该文章
 */
async function openArticleFromDigest(article: Article) {
  await articlesStore.selectArticle(article.id)
}

/**
 * 打开订阅源管理弹窗
 *
 * 只需装入目标 Feed：名称 / 链接 / 文件夹副本的回填由 FeedManageModal
 * watch(:feed) 完成。由右键菜单的「编辑订阅…」触发（右键本身不改变选中态），
 * 故不会连带切走当前正在读的文章。
 */
function openManage(feed: Feed) {
  managingFeed.value = feed
}

/**
 * 关闭订阅源管理弹窗
 *
 * 置空 `managingFeed` 即让 FeedManageModal 的 `open` 不成立（BaseModal 隐藏面板）；
 * 副本与错误提示由弹窗组件在下一次打开时自行重置。
 */
function closeManage() {
  managingFeed.value = null
}

// ─── 订阅源配置右键菜单 ─────────────────────────────────────────────────────

/**
 * 右键菜单中央 store
 *
 * 菜单实例、关闭策略、焦点归还都在 store 里（全应用只有一个实例）；
 * 本组件只负责「订阅源这一行有哪些项、每项做什么」。
 */
const ctxMenuStore = useContextMenuStore()

/**
 * 构造某个订阅源的菜单项
 *
 * 「移动到文件夹」的子项按当前文件夹列表动态生成，并把该源**当前所在**的那一项
 * 置灰——列出来是为了看得见归属，而不是给一个点了没反应的选项。
 *
 * @param feed - 被右键的订阅源
 * @returns 菜单项数组
 */
function feedMenuItems(feed: Feed): ContextMenuItem[] {
  const currentFolder = feed.folder_id || 0
  const folderChildren: ContextMenuItem[] = [
    { key: 'move:0', label: '未分类', disabled: currentFolder === 0 },
    ...feedsStore.folders.map((f) => ({
      key: `move:${f.id}`,
      label: f.name,
      disabled: f.id === currentFolder,
    })),
  ]
  // 结构性编辑（重命名 / 移动 / 取消订阅）不做模式闸门：桌面端右键菜单本身已是
  // 二次入口，取消订阅还会弹「不可恢复」确认，再加一层模式只会让改个源名多走两步。
  // 防错交给动作自身的分级（危险项红色 + 确认）与可逆性，而非前置拦截。
  return [
    { key: 'refresh', label: '刷新', icon: CTX_ICONS.refresh },
    { key: 'markAllRead', label: '全部标记为已读', icon: CTX_ICONS.check },
    { key: 'sep-1', separator: true },
    { key: 'edit', label: '编辑订阅…', icon: CTX_ICONS.edit },
    {
      key: 'move',
      label: '移动到文件夹',
      icon: CTX_ICONS.folder,
      children: folderChildren,
    },
    { key: 'copyUrl', label: '复制订阅链接', icon: CTX_ICONS.link },
    { key: 'sep-2', separator: true },
    { key: 'unsubscribe', label: '取消订阅', icon: CTX_ICONS.trash, danger: true },
  ]
}

/**
 * 构造某个订阅源的动作表
 *
 * 动作与菜单项一一对应（key 相同）。失败由中央 store 统一弹「操作失败」，
 * 这里不再各自 try/catch——六个区域各写一遍错误提示，最终会长出六种措辞。
 *
 * @param feed - 被右键的订阅源
 * @returns key → 动作
 */
function feedMenuActions(feed: Feed): Record<string, () => void | Promise<void>> {
  const actions: Record<string, () => void | Promise<void>> = {
    refresh: async () => {
      await feedsStore.refreshOneFeed(feed.id)
      // 刷新的正是当前在读的源时，列表要跟着取回新文章——否则"刷新成功但列表没变"
      // 看起来像没生效。标签视图下不能这样重载：loadArticles 会同时带上 tagId 与
      // feedId，两个范围取交集必为空。
      if (articlesStore.tagFilterId === null && feedsStore.selectedFeed?.id === feed.id) {
        await articlesStore.loadArticles(feed.id)
      }
    },
    // 复用 store 的批量置已读：它内部会重算未读数并重载侧边栏角标。
    // 注意 store 会把当前标签范围一并带上，故标签视图下这里是"该源 ∩ 该标签"，
    // 与文章列表「全部已读」的既有口径一致。
    markAllRead: () => articlesStore.markAllRead(feed.id),
    edit: () => openManage(feed),
    copyUrl: () => navigator.clipboard.writeText(feed.url),
    // 刻意不弹确认框：删除改成「立即生效 + 6 秒内撤销」，用撤销兜底而不是打断每一次操作
    unsubscribe: () => feedsStore.unsubscribeFeed(feed.id),
  }
  actions['move:0'] = () => feedsStore.moveFeedToFolder(feed.id, 0)
  for (const f of feedsStore.folders) {
    actions[`move:${f.id}`] = () => feedsStore.moveFeedToFolder(feed.id, f.id)
  }
  return actions
}

/**
 * 在哪一行、哪个位置弹出配置菜单
 *
 * 鼠标路径直接用事件坐标；键盘路径（Shift+F10 / 菜单键）没有坐标，
 * 退化锚到该行的左下角——菜单仍贴着用户正在操作的那一行。
 *
 * @param feed - 被右键的订阅源
 * @param e - 触发事件（鼠标或键盘）
 * @returns 无返回值
 */
function onFeedContextMenu(feed: Feed, e: MouseEvent | KeyboardEvent) {
  // 两个浮层互斥：底部「更多」菜单留着的话，会与本菜单同屏出现两个浮层面板
  showMoreMenu.value = false
  const viaKeyboard = !(e instanceof MouseEvent)
  const row = (e.target as HTMLElement | null)?.closest<HTMLElement>('.feed-item') ?? null
  let x = 12
  let y = 12
  if (e instanceof MouseEvent) {
    x = e.clientX
    y = e.clientY
  } else if (row) {
    const r = row.getBoundingClientRect()
    x = r.left + 12
    y = r.bottom - 4
  }
  ctxMenuStore.open({
    scope: 'feed',
    x,
    y,
    anchor: row,
    viaKeyboard,
    items: feedMenuItems(feed),
    actions: feedMenuActions(feed),
  })
}

/**
 * 响应菜单按钮的面板开合请求
 *
 * 作为 `toggle-feed-panel` 事件的处理器：面板开合是纯展示态，
 * 放到 store 里会成为无业务含义的全局状态，故留在组件内。
 *
 * @returns 无返回值
 * @副作用 翻转 isOpen
 */
function handleToggleFeedPanel() {
  isOpen.value = !isOpen.value
}

/**
 * 响应「打开添加订阅弹窗」请求（`o` 快捷键 / 命令面板入口）
 *
 * 弹窗挂在本组件模板里、由局部状态 `showAdd` 控制，派发方 `App.vue` 够不着。
 * 走 window 事件而非提升开关到 store：与既有的 `toggle-feed-panel`、
 * `reveal-in-list` 同构，都是"本组件自持的瞬时展示态"。
 *
 * # 为什么不需要防重
 * 弹窗一旦打开，`dialogStack` 计数立刻 +1，`App.vue` 的全局快捷键守卫
 * 会因此整体让路——重复按 `o` 不会叠出第二个弹窗。
 *
 * @returns 无返回值
 * @副作用 置位 showAdd
 */
function handleOpenAddFeed() {
  showAdd.value = true
}

/**
 * 响应「打开收录弹窗」请求（`c` 快捷键 / 命令面板入口）
 *
 * 与 `open-add-feed` 同一套机制：弹窗是本组件的局部状态，派发方够不着。
 * 防重同样由 `App.vue` 的弹窗守卫负责，不必在这里判。
 *
 * @returns 无返回值
 * @副作用 置位 showCollect
 */
function handleOpenCollect() {
  showCollect.value = true
}

/**
 * 收录成功后的编排
 *
 * 三件事的顺序有讲究：
 * 1. 先重载订阅源：未读数与"手动收录"源都由后端重算，本地猜不出来；
 * 2. 再重载当前列表（按用户此刻选中的源，不是"全部"）：强行切到全部会把
 *    用户从正在看的源里拽走，而收录本身不该改变他的位置。新条目在单源视图下
 *    不出现是**正确**的——它不属于那个源；
 * 3. 最后给一条带「查看」的提示：收录是"先存下、稍后再看"的动作，多数人不想
 *    立刻被弹进阅读页，但需要一个直达入口。
 *
 * @param id - 新文章 ID
 * @returns 无返回值
 * @副作用 重载 feeds / articles，并弹出含「查看」动作的提示
 */
async function onCollected(id: number) {
  await feedsStore.loadFeeds()
  await articlesStore.loadArticles(feedsStore.selectedFeed?.id ?? null)
  toastStore.show('已收录，可在全部文章里找到', {
    action: { label: '查看', onClick: () => void articlesStore.selectArticle(id) },
  })
}

/**
 * 响应 `reveal-in-list`：把目标订阅源滚进视野、把胶囊滑过去、播一次定位脉冲
 *
 * 派发方是 `utils/navigateToArticle`（研究工作台 / 实体仪表盘 / 命令面板共用）。
 * 目标源可能落在**已折叠**的分组里，故必须先展开那一组再测位置——否则量到的
 * 是 0 高度，滚动与胶囊都会落到列表顶部。
 *
 * 用 `block: 'nearest'` 而非居中：订阅栏多数时候一屏装得下，定位不该为了一次
 * 跳转把整栏推到别处；只有目标真的被遮住时才补上那一点。
 *
 * @param e - `reveal-in-list` 事件，detail 含 feedId
 * @returns 无返回值
 */
async function onRevealInList(e: Event) {
  const feedId = (e as CustomEvent<{ feedId: number }>).detail?.feedId
  if (typeof feedId !== 'number') return

  // 找出目标源所属分组，展开它（若已展开则 next 保持原样，Set 替换仍会触发一次重算）
  const target = feedsStore.feeds.find((f) => f.id === feedId)
  let expanded = false
  if (target) {
    const key = target.folder_id ? 'f' + target.folder_id : 'uncat'
    if (collapsed.value.has(key)) {
      const next = new Set(collapsed.value)
      next.delete(key)
      collapsed.value = next
      expanded = true
    }
  }

  const list = feedListRef.value
  if (!list) return
  const selector = `.feed-item[data-feed-id="${feedId}"]`
  if (!list.querySelector(selector)) return

  if (expanded) {
    // 展开动画 280ms（见 `.folder-body` 的 transition）：动画中途量到的是被压扁的
    // 高度，等于折叠前的 0，滚动会落到错位置。等它跑完再落位。
    await new Promise((r) => setTimeout(r, 300))
  }

  // 展开后分组内容是重新渲染的，先前那个节点可能已作废，故重新取一次
  const el = list.querySelector<HTMLElement>(selector)
  if (!el) return
  el.scrollIntoView({ block: 'nearest' })
  feedCapsule.value?.sync(el)
  feedCapsule.value?.pulse()
}

/**
 * 注册面板开合的事件监听
 *
 * 监听挂在 window 上（而非常规的模板事件），是因为派发方（标题栏菜单按钮）是互不关联的兄弟组件。
 * 选择在 onMounted 注册而非模块顶层执行，可确保组件销毁前能成对移除。
 *
 * @returns 无返回值
 * @副作用 在 window 上注册 `toggle-feed-panel` / `reveal-in-list` / `open-add-feed` 监听
 */

onMounted(() => {
  // 侧边栏分组依赖文件夹列表，挂载时拉取一次（失败仅记日志，不阻塞订阅源展示）
  feedsStore.loadFolders()
  // 标签分区同样需要在挂载时取一次目录；失败仅在 store 里记 error，不影响订阅源列表
  tagsStore.loadTags()
  window.addEventListener('toggle-feed-panel', handleToggleFeedPanel)
  window.addEventListener('reveal-in-list', onRevealInList)
  window.addEventListener('open-add-feed', handleOpenAddFeed)
  window.addEventListener('open-collect', handleOpenCollect)

  // 列表内容是异步到达的（feeds/folders 都走 invoke），首帧没有条目可测量。
  // watch 选中态而非一次性调用：无论是挂载时的首绘、还是启动即带选中态的恢复场景，
  // 都会在数据到达那一次触发同步。
  watch(
    () => [feedsStore.feeds, feedsStore.selectedFeed, collapsed.value, articlesStore.tagFilterId] as const,
    () => {
      // 统一在此同步胶囊：此时选中态与 DOM 的 active 类都已更新，
      // 量到的必然是本次真正选中/变化的那一项，故不会滞后也不会错位。
      const sliding = clickedRecently
      clickedRecently = false
      void nextTick(() => syncCapsule(sliding))
    },
    { immediate: true, deep: false },
  )
})

/**
 * 清理事件监听
 *
 * 必须与 onMounted 中注册的监听成对移除，否则组件卸载后处理器仍持有组件闭包，
 * 既会造成内存泄漏，也会在重复挂载时让一次点击触发多次翻转。
 *
 * @returns 无返回值
 * @副作用 从 window 上移除 `toggle-feed-panel` 监听
 */
/**
 * 处理文档级点击：点击更多菜单外部时关闭下拉
 *
 * @param e - 鼠标事件
 */
/**
 * 打开更多菜单：先算好定位再显示
 *
 * 必须等菜单**已渲染**才能拿到它的高度，故nextTick 后再写样式；
 * 否则只能按估算高度定位，菜单会偏。
 */
async function toggleMoreMenu() {
  showMoreMenu.value = !showMoreMenu.value
  if (!showMoreMenu.value) return
  const btn = moreMenuRef.value?.querySelector('button')
  if (!btn) return
  const r = btn.getBoundingClientRect()
  // 贴在按钮正上方、左侧对齐（按钮贴近面板左缘，居中会向左溢出视口）
  dropdownStyle.value = {
    left: `${r.left}px`,
    top: `${r.top}px`,
  }
}

function onDocClick(e: MouseEvent) {
  // 移动浮层与「更多」菜单各自独立：点任何一个的外部都收起它自己
  if (showMoveMenu.value) {
    const t = e.target as Node | null
    const inside =
      !!t && (moveMenuRef.value?.contains(t) || moveDropdownRef.value?.contains(t))
    if (!inside) showMoveMenu.value = false
  }
  if (!showMoreMenu.value) return
  const target = e.target as Node | null
  if (!target) return
  // 点击触发按钮或菜单本体（含其子元素）时不关闭——
  // 菜单已 Teleport 到 body，不再是 moreMenuRef 的子节点，两者都要判
  if (moreMenuRef.value?.contains(target)) return
  if (dropdownRef.value?.contains(target)) return
  showMoreMenu.value = false
}

onMounted(() => {
  document.addEventListener('click', onDocClick)
  // Esc 退出批量模式（文档级，见 onDocKeydown 的说明）
  document.addEventListener('keydown', onDocKeydown)
})

/**
 * 订阅源后台抓取失败提示
 *
 * 修改链接后后台重抓失败（地址写错 / 站点不可达）只会体现在事件里，
 * 不弹提示的话用户完全无从察觉链接没生效。用 watch 而非在 store 内直接弹窗，
 * 是为了让 store 保持纯状态、提示形式统一由界面决定。
 */
watch(
  () => feedsStore.feedError,
  async (msg) => {
    if (!msg) return
    await modalStore.showAlert({ title: '订阅源抓取失败', message: msg })
    feedsStore.clearFeedError()
  }
)

onUnmounted(() => {
  window.removeEventListener('toggle-feed-panel', handleToggleFeedPanel)
  window.removeEventListener('reveal-in-list', onRevealInList)
  window.removeEventListener('open-add-feed', handleOpenAddFeed)
  window.removeEventListener('open-collect', handleOpenCollect)
  document.removeEventListener('click', onDocClick)
  document.removeEventListener('keydown', onDocKeydown)
})
</script>

<style scoped>
.feed-panel {
  /* 列宽由拖拽分隔条控制（App.vue 写入 --feed-w 并持久化到 localStorage）。
     不能写死像素值：scoped 选择器带 data-v 属性，特异性压过 styles.css 的
     全局 `.feed-panel { width: var(--feed-w) }`，硬编码会让拖拽形同虚设。
     ——2026-12-01：min(设定值, 22vw) 与 min-width 兜底已上移到 App.vue 的
     colWidths（JS 统一按"视口 − 导航 − 正文下限"压缩）。这里只消费结果，
     不再自带一层压缩：两处各压一次会得到"拖到 300 实际 264"的错位。 */
  width: var(--feed-w, 260px);
  min-width: 0;
  /* 不透明面板。三栏都是外壳内的分区，壳本身已是不透明的 --surface，
     再给分区叠半透明白 + 背景模糊没有任何东西可折射（背后就是壳），
     纯粹是每帧一次无用的合成。
     2026-12-01 再压深一档到 --nav-bg：此前与文章栏同为 --surface-muted，
     两者只能靠一根常驻 1px 竖线分开。补出第三档后边界由明度差承担，
     竖线退成透明的分隔条（见 styles.css .col-resizer），三栏才读作"一块界面里的三个区"
     而不是"三块板拼起来"。纸色仍是最亮处，"往哪儿看"的答案不变。 */
  background: var(--nav-bg);
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  /* 顶部让位由父级 .app-body 的 padding 统一负责，此处不再重复添加，
     否则会形成两层叠加的内边距（两处各一个 --tb-h，视觉上出现大片空白） */
  height: 100%;
  overflow: hidden;
  /* 外壳满窗后无圆角，本栏也不需要 */
  border-radius: var(--shell-r) 0 0 var(--shell-r);
}

.feed-search-wrap {
  /* 高度与另两栏首行统一（--colhead-h）：三栏并排时顶部横线必须等高。
     原先用上下 padding 撑出 50px，比列表栏的今日概览首行高 9px。
     改定高 + 垂直居中后，内部输入框（30px）仍有 9px 余量，观感不变。 */
  display: flex;
  align-items: center;
  height: var(--colhead-h);
  padding: 0 var(--sp-3);
}
.feed-search {
  position: relative;
  flex: 1;
  min-width: 0;
}
.feed-search input {
  width: 100%;
  height: 30px;
  border: none;
  border-radius: var(--r-md);
  padding: 0 var(--sp-3) 0 30px;
  font-size: var(--fs-sm);
  background: var(--fill);
  color: var(--text-primary);
  outline: none;
  transition: background 0.15s;
}
.feed-search input:focus {
  background: var(--cap-feed);
  box-shadow: 0 0 0 1px var(--primary);
}
.feed-search input::placeholder { color: var(--text-tertiary); }
.feed-search .s-icon {
  position: absolute;
  left: 8px;
  top: 50%;
  transform: translateY(-50%);
  color: var(--text-tertiary);
  pointer-events: none;
}

/* 订阅列表滚动区：右侧被滚动条占掉 --sb-w，故左侧补同等宽度做配重，
   让订阅源项的 hover / 选中背景在左右两侧留出等宽空白（否则视觉偏左）。
   滚动条风格统一收敛到 styles.css 全局规则，此处不再单独重写。

   position: relative 是滑动胶囊的定位基准：胶囊测的是条目的 offsetTop，
   两者必须在同一坐标系里，否则胶囊会按错误的基准偏移。 */
.feed-list {
  position: relative;
  flex: 1;
  overflow-y: auto;
  /* 恒定预留滚动条槽位（WebKitGTK 2.52 支持）：自定义滚动条是占位式而非 overlay，
     内容一旦越过视口就吃掉 6px 宽，展开文件夹的瞬间文件夹头的右对齐未读角标
     （.feed-item-count 的 margin-left:auto）会左移 6px、折叠又弹回。
     stable 让槽位常在，折叠 / 展开两态内容盒等宽，角标不再横跳；
     顺带让折叠态右侧也是 8+6px，与左侧的 --sb-w 配重对称。 */
  scrollbar-gutter: stable;
  padding: var(--sp-1) var(--sp-2) var(--sp-1) calc(var(--sp-2) + var(--sb-w, var(--sp-1)));
  /* 胶囊默认左右各留 8px，与条目自身 padding 对齐 */
  --cap-left: var(--sp-2);
  --cap-right: var(--sp-2);
}

/* 加载态骨架屏：按真实 .feed-item 的几何铺排（28px 圆形头像 + 右侧两行文字），
   间距与 .feed-item 的 padding / gap 完全一致，保证加载完成时列表不跳版。
   两行文字模拟「订阅源名 + 未读数」，第二行用短条制造长度差。 */
.skeleton-row {
  /* 行的 display/align 来自全局基座（styles.css），这里只补与 .feed-item 对齐的几何
     （gap sp-3 / padding 6px 8px，与 FeedListItem 同步收紧） */
  gap: var(--sp-3);
  padding: 6px var(--sp-2);
  /* 与 .feed-item 的 margin-bottom 保持一致：骨架屏行间距若比真实行松，
     加载完成时整列会往上收，肉眼可见跳动 */
  margin-bottom: var(--sp-025);
}
.sk-avatar {
  width: 28px;
  height: 28px;
  flex-shrink: 0;
  border-radius: 8px;
  background: var(--fill-secondary);
  animation: sk-shimmer 1.4s ease-in-out infinite;
  background-size: 200% 100%;
  background-image: linear-gradient(
    90deg,
    var(--fill) 0%,
    var(--fill-secondary) 50%,
    var(--fill) 100%
  );
}
.sk-lines {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}

/* ─── 文件夹分组 ─────────────────────────────────────────── */
.folder-group { margin-bottom: var(--sp-025); }
/* 折叠容器：用 grid-template-rows: 1fr→0fr 做高度动画，
   无需测量真实内容高度（groupedFeeds 每次都会产出新数组，测高度既贵又易错）。
   内层 div 必须有 overflow:hidden 才会被 0fr 真正压扁。
   展开 / 折叠互为逆过程，复用同一条声明。 */
.folder-body {
  display: grid;
  grid-template-rows: 1fr;
  transition: grid-template-rows 0.28s var(--ease-slide);
}
.folder-body > div { overflow: hidden; min-height: 0; }
.folder-group.collapsed .folder-body { grid-template-rows: 0fr; }
/* 折叠时子项淡出：单纯压扁会让文字"被挤扁"，与淡出叠加才像收起 */
.folder-body > div > * { transition: opacity 0.16s linear; }
.folder-group.collapsed .folder-body > div > * { opacity: 0; }

.folder-head {
  display: flex;
  align-items: center;
  gap: var(--sp-05);
  padding: var(--sp-15) var(--sp-2) var(--sp-1);
  cursor: pointer;
  /* 分组名用句首大写 + 500 字重，不用全大写 + 加宽字距。
     全大写加宽字距是"仪表盘标签"的做法：汉语环境下它只对英文分组名生效，
     中英混排时一行里出现两种字母形态，比不加还乱。 */
  font-size: var(--fs-xs);
  font-weight: 500;
  color: var(--text-tertiary);
}
.folder-head:hover { color: var(--text-secondary); }
/* 折叠箭头：改用 SVG 图标（原先用 ▸ / ▾ 字符，宽高随字体渲染不稳定，
   水滴需要相对它定位）。折叠时旋转 90° —— 用 transition 而非换字符，跳变更像物理开合。 */
.folder-caret {
  position: relative;
  width: 12px; height: 12px; flex-shrink: 0;
  display: flex; align-items: center; justify-content: center;
}
.folder-caret svg {
  width: 9px; height: 9px;
  transition: transform var(--dur) var(--ease);
}
.folder-group.collapsed .folder-caret svg { transform: rotate(-90deg); }

/* 水滴：从折叠点分裂后坠落淡出。与高度动画同步发生，是全文唯一使用该动效的地方。 */
.folder-drop {
  position: absolute;
  left: 50%; top: 50%;
  width: 5px; height: 5px;
  margin: -2.5px 0 0 -2.5px;
  border-radius: 50%;
  background: var(--primary);
  pointer-events: none;
  animation: folder-drop-split 0.46s var(--ease-slide) forwards;
}
@keyframes folder-drop-split {
  0%   { transform: translate(0, 0) scale(0.3); opacity: 0; }
  22%  { opacity: 0.9; }
  100% { transform: translate(var(--dx), var(--dy)) scale(0.85); opacity: 0; }
}
/* 无障碍：关掉动效后水滴不播，但折叠本身仍有过渡，交互不受影响 */
@media (prefers-reduced-motion: reduce) {
  .folder-drop { animation: none; opacity: 0; }
}
.folder-name { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

/* 标签行：与 .feed-item 同构，但首元素是可着色的色点而不是头像
   —— 标签没有图标，用自身颜色做视觉锚点最直接。
   选中态底色与指示条已移除：改由滑动胶囊统一表达，此处只留文字主色。 */
.tag-row {
  position: relative;
  z-index: 1;
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-15);
  margin-bottom: var(--sp-025);
  border-radius: var(--r-md);
  cursor: pointer;
  transition: background var(--dur) var(--ease);
}
/* hover 底色已移除：与 .feed-item 同理由 hover 胶囊接管（见 SelectCapsule.vue） */
.tag-row:hover { background: transparent; }
.tag-row.active { background: transparent; }
.tag-row-dot {
  width: 8px;
  height: 8px;
  border-radius: var(--r-pill);
  flex-shrink: 0;
}
.tag-row-name {
  flex: 1;
  min-width: 0;
  font-size: var(--fs-sm);
  color: var(--text-secondary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.tag-row.active .tag-row-name { color: var(--cap-active-fg); font-weight: 600; }
/* 选中态未读点取品牌色，与订阅源条目的选中文字同源 */
.tag-row.active .tag-row-dot { box-shadow: 0 0 0 2px color-mix(in srgb, var(--brand) 28%, transparent); }

/* ─── 底部工具条（单行图标） ─────────────────────────────────────────────────
   替代原先 4 个整行按钮（~170px）：一行 ~46px，列表区多出约 130px 纵向空间。
   图标按钮全部带 title 悬浮提示弥补去掉的文字标签。 */
.feed-toolbar {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  padding: var(--sp-2) var(--sp-3);
  border-top: 1px solid var(--float-edge);
  /* 透明：面板已是统一表面，实色底会把表面截断成上下两段。
     上边缘补一道内高光，代替原先靠 --surface 拉开的那层关系。 */
  box-shadow: inset 0 1px 0 var(--float-hi);
  background: transparent;
}
.tool-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: var(--sp-1);
  min-width: 30px;
  height: 30px;
  padding: 0 var(--sp-2);
  border: none;
  border-radius: var(--r-md);
  background: none;
  color: var(--text-tertiary);
  cursor: pointer;
  transition: background var(--dur) var(--ease), border-color var(--dur) var(--ease), color var(--dur) var(--ease);
  font-family: inherit;
}
.tool-btn:hover {
  background: var(--fill);
  color: var(--text-primary);
}
/* 「···」菜单展开态：填充高亮 + 主色，提示菜单当前打开（再点收起） */
.tool-btn.active {
  background: var(--fill-secondary);
  color: var(--primary);
}
.tool-btn svg {
  width: 15px;
  height: 15px;
  flex-shrink: 0;
}
.tool-spacer {
  flex: 1;
}
/* 刷新进行中：图标旋转 + n/m 进度小字（进度来自后端逐源广播，见 progressText） */
.tool-btn.refreshing svg {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}
.refresh-progress {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  /* 进度数字用等宽数字：n/m 跳动时宽度稳定不抖 */
  font-variant-numeric: tabular-nums;
}

/* ─── 批量操作条 ─────────────────────────────────────────── */
/* 已选计数：等宽数字，勾选增减时宽度不抖 */
.sel-count {
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
/* 文字按钮（「完成」）：与图标按钮同高，靠内边距自撑宽度 */
.tool-btn.tool-text {
  width: auto;
  min-width: 0;
  padding: 0 var(--sp-2);
  font-size: var(--fs-xs);
  color: var(--text-secondary);
}
.tool-btn.tool-text:hover {
  color: var(--text-primary);
}
/* 危险按钮：只在可用时取 danger 色，禁用态与其它按钮同样弱化 */
.tool-btn.is-danger:not(:disabled):hover {
  color: var(--danger-text);
}
.tool-btn:disabled {
  opacity: 0.4;
  cursor: default;
}
/* 禁用态不该还有 hover 反馈（没有"按下会生效"这回事） */
.tool-btn:disabled:hover {
  background: none;
  color: var(--text-tertiary);
}
/* 批量模式下标签行不参与选择：压暗并切断指针。
   留着可点会更糟——用户会期待"标签也能批量处理"，但它确实不在本模式的范围内 */
.feed-list.is-selecting .tag-row {
  pointer-events: none;
  opacity: 0.5;
}

/* ─── 「更多」下拉菜单 ─────────────────────────────────────────────────────── */
.more-menu-wrap {
  position: relative;
}
/* Teleport 到 body 后改为 fixed：由 JS 按按钮的视口坐标定位（见 dropdownStyle），
   transform: translateY(-100%) 把它推到按钮上方，8px 间距用 margin 补。 */
.more-dropdown {
  position: fixed;
  transform: translateY(calc(-100% - 8px));
  min-width: 160px;
  background: var(--float-bg);
  border: 1px solid var(--float-edge);
  border-radius: var(--r-lg);
  box-shadow:
    inset 0 1px 0 var(--float-hi),
    var(--shadow-pop);
  padding: var(--sp-05);
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
  /* Teleport 到 body 后脱离面板的层叠上下文，须给全局层级。
     取 950：高于面板光斑等装饰层，低于 BaseModal 的 1000——
     点菜单项打开的弹窗必须盖住菜单，否则菜单会浮在弹窗之上。 */
  z-index: 950;
}
.dropdown-item {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-3);
  border: none;
  background: none;
  border-radius: var(--r-md);
  font-size: var(--fs-sm);
  color: var(--text-primary);
  cursor: pointer;
  text-align: left;
  font-family: inherit;
  transition: background 0.15s;
  width: 100%;
}
.dropdown-item:hover {
  /* 主题色淡底而非中性灰：菜单底是浮层表面，中性灰叠在上面显脏；
     且与选中胶囊共用 --cap-hover-bg，两处 hover 是同一套语言。 */
  background: var(--cap-hover-bg);
  color: var(--primary);
}
.dropdown-item svg {
  flex-shrink: 0;
  width: 14px;
  height: 14px;
}
</style>
