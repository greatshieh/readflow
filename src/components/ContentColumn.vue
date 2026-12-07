<template>
  <!-- 正文阅读栏：三栏布局的"右列"，自身是一个独立 flex 列。
       结构：顶栏工具条 → 标题/meta → 摘要卡 + 正文（+ 内嵌网页视图），
       另有右下角两个 FAB（研究事件 / 文章追问）与图片灯箱；
       未选中文章时显示空状态引导页。
       四个子组件各管一块：ContentToolbar（顶栏）、ArticleSummaryCard（摘要卡）、
       ResearchFab（研究事件 FAB + 面板）、HighlightPalette（高亮调色板）。 -->
  <div class="content-column" ref="columnRoot">
    <!-- 阅读进度线：2px 主色细线压在正文栏最上缘，随滚动从左向右推进。
         它是"专业阅读器"的物理反馈——长文里随时能看出还剩多少，不必回头看滚动条。
         absolute 不参与布局、pointer-events:none 不拦点击；进度为 0 时整条淡出，
         避免未开始阅读就在顶上留一根短刺。 -->
    <div class="read-rail" :class="{ idle: readingRatio <= 0.004 }" aria-hidden="true">
      <span :style="{ transform: `scaleX(${readingRatio})` }"></span>
    </div>
    <!-- 来源上下文栏：从研究工作台（报告 / 时间线 / 论点）跳到文章后出现，返回送达后消失。
         它必须是 `.content` 的**兄弟**而不是子级：栏的可见条件只有一个
         （`originTrail.current` 非空），与是否选中文章无关——文章被清理 / 被筛选掉 /
         用户取消选中时，正文栏回到空态，但用户仍然要能回来源。所以未选中文章时这条栏也在。 -->
    <OriginBar v-if="originTrail.current" />
    <!-- 正文内容：仅在存在选中文章时渲染 -->
    <div class="content" v-if="selectedArticle" :class="{ 'has-rail': railShown }" @click="showArticleList = true">
      <!-- 顶部固定工具条：对齐 Folo 的 Entry ActionBar（标记已读/未读 · 收藏 · 标签 ·
           目录 · 译文 · 专注 · 导出 · 更多）。
           浮层开合、外点关闭与 Esc 由工具条自持；只有"切译文"与"打开原文"两个会改变
           本栏渲染结果的动作回抛给这里（showTranslation / webViewUrl 都是本栏状态）。 -->
      <ContentToolbar
        v-show="!webViewUrl"
        :article="selectedArticle"
        :toc-items="tocItems"
        :scroll-el="readingScrollRef"
        :show-translation="showTranslation"
        :translation-generating="translationGenerating"
        :ai-translation-enabled="aiTranslationEnabled"
        @toggle-translation="toggleTranslation"
        @open-url="openUrl"
      />

      <!-- 标题区：标题 + 元信息（工具条下方、固定不滚动） -->
      <div class="content-head">
        <h1 class="content-title">{{ selectedArticle.title }}</h1>
        <div class="content-meta">
          <!-- 来源名：自填来源优先（手动收录的公告 / 纪要），否则回退到订阅源名。
               手动条目的归属源统一是「手动收录」，只显示它等于把用户填的来源丢了 -->
          <span class="content-source">{{ selectedArticle.source_name || getFeedName(selectedArticle.feed_id) }}</span>
          <span class="content-time">{{ formatFullDate(selectedArticle.published_at) }}</span>
          <span class="content-author" v-if="selectedArticle.author">· {{ selectedArticle.author }}</span>
        </div>
        <!-- 生成状态行：只承载"翻译中"与错误提示。
             摘要的生成进度已移入摘要卡片内部（此处不再重复显示，避免两处同时转圈） -->
        <div class="ai-status" :class="{ error: !!articlesStore.aiError, 'is-generating': articlesStore.generating }" v-if="showToolbarAiStatus">
          <template v-if="articlesStore.generating">
            <span class="ai-spinner"></span>
            <span class="ai-status-text">{{ aiStatusText }}</span>
          </template>
          <template v-else-if="articlesStore.aiError">
            <svg class="ai-err-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M12 3 2 20h20L12 3z" />
              <line x1="12" y1="9.5" x2="12" y2="14.5" />
              <circle cx="12" cy="17" r="0.9" fill="currentColor" stroke="none" />
            </svg>{{ articlesStore.aiError }}
          </template>
        </div>
      </div>

      <!-- 内嵌视频播放器：YouTube 源（RSSHub 等）的文章直接在此播放，
           不必跳转网页视图或系统浏览器。地址由 utils/videoEmbed 从文章链接
           提取 ID 后构造（youtube-nocookie.com/embed/{id}），非视频文章不渲染。
           与附件播放器同位置同性质：滚动区之外常驻可见，边读边看。
           sandbox 只授播放必需能力；src 是前端构造的受信地址，不含 RSS 原文 URL。 -->
      <div class="embed-player" v-if="videoEmbedUrl">
        <div class="ep-label">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <polygon points="6 4 20 12 6 20 6 4"></polygon>
          </svg>
          视频
        </div>
        <iframe
          class="embed-iframe"
          :src="videoEmbedUrl"
          sandbox="allow-scripts allow-same-origin allow-presentation"
          allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
          referrerpolicy="no-referrer"
          loading="lazy"
          title="视频播放器"
        ></iframe>
      </div>

      <!-- 媒体附件播放器：播客音频 / 视频源直接内嵌播放，置于标题与正文之间，
           常驻可见（在滚动区之外），便于边读边听。无附件时不渲染。 -->
      <div class="enclosure-player" v-if="enclosureUrl">
        <div class="ep-label">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <polygon points="6 4 20 12 6 20 6 4"></polygon>
          </svg>
          {{ enclosureIsVideo ? '视频' : '播客音频' }}
        </div>
        <audio v-if="!enclosureIsVideo" :src="enclosureUrl" controls preload="metadata"></audio>
        <video v-else :src="enclosureUrl" controls preload="metadata" playsinline></video>
      </div>

      <!-- 阅读内容区：文章视图（.reading-scroll）与网页视图（.webview-wrap）承载 -->
      <div class="content-body-area">
        <div
          class="reading-scroll"
          ref="readingScrollRef"
          v-show="!webViewUrl"
          @scroll.passive="onReadingScroll"
        >
          <!-- 摘要卡片：生成中即提前出现（卡片内自带转圈 + 骨架屏），
               生成完成后骨架替换为摘要正文，避免进度提示游离在卡片之外 -->
          <!-- 摘要卡片：有摘要或正在生成时出现，卡片内部自带转圈 + 骨架屏 -->
          <ArticleSummaryCard
            v-if="selectedArticle?.ai_summary || summaryGenerating"
            :summary="selectedArticle?.ai_summary ?? null"
            :streaming-text="streamingSummary"
            :generating="summaryGenerating"
          />

          <div
            class="content-body"
            ref="contentBodyRef"
            v-html="displayContent"
            @click="onContentClick"
            @mouseup="onContentMouseUp"
            @contextmenu.prevent="onContentContextMenu"
          ></div>
        </div>
        <div class="webview-wrap" v-if="webViewUrl">
          <iframe class="webview-iframe" :src="webViewUrl" referrerpolicy="no-referrer"></iframe>
          <button class="webview-back" @click="closeWebView" title="返回正文">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
              <line x1="19" y1="12" x2="5" y2="12"></line>
              <polyline points="12 19 5 12 12 5"></polyline>
            </svg>
            <span>正文</span>
          </button>
        </div>
      </div>
    </div>

    <!-- 右侧参考栏：宽窗下常驻（目录 / 追问），窄窗完全不渲染、追问退回 FAB。
         它必须是 `.content-column` 的子级而不是 `.content` 的：正文的标题与正文列
         都靠 `max-width: --read-max + margin: auto` 居中，塞进 `.content` 的纵向流里
         会让居中基准变成"扣掉参考栏之后的宽度"，与正文错开半个栏宽。
         改为绝对定位浮在右缘 + 正文侧 padding-right 让位，两者共用同一块内容盒。 -->
    <ReadingRail
      v-if="railShown"
      :toc="tocItems"
      :article="selectedArticle"
      :scroll-el="readingScrollRef"
    />

    <!-- 高亮调色板：选中正文文字后浮出（外观与"保住选区"的交互见 HighlightPalette.vue）。
         extra 插槽是「挂到论点」入口——论点必须能在读到它的那一刻记下，
         让人先离开文章再去别处挂，人就会放弃（设计文档 §4.2 的第一落点）。 -->
    <HighlightPalette
      v-if="selectedArticle && showHighlightPalette"
      :colors="HIGHLIGHT_COLORS"
      :x="palettePos?.x ?? null"
      :y="palettePos?.y ?? null"
      @pick="createHighlight"
      @annotate="annotateSelection"
      @cancel="cancelHighlight"
    >
      <template #extra>
        <button class="palette-thesis" type="button" @click.stop="openThesisPicker($event)">
          挂到论点
        </button>
      </template>
    </HighlightPalette>

    <!-- 批注气泡：点击正文里的高亮块浮出（定位、为什么用 fixed 见组件头注释） -->
    <HighlightNoteBubble
      v-if="activeHighlight && bubbleAnchor"
      :highlight="activeHighlight"
      :anchor="bubbleAnchor"
      @save="(note: string) => updateNote(activeHighlight!.id, note)"
      @remove="removeActiveHighlight"
      @close="closeBubble"
    />

    <!-- 挂到论点的二级面板：选论点 + 标立场。
         单独一层而不是塞进调色板：调色板一行放不下 6 个论点 + 3 个立场，
         挤进去会把"高亮四色"这个主功能推到看不见。
         位置默认贴在工具条下方；调色板跟鼠标走时改由 `tpStyle` 定位到它正下方，
         否则两个浮层会隔着半屏，用户不知道后者是前者点出来的。 -->
    <div
      v-if="thesisPicker"
      class="thesis-picker"
      :class="{ 'is-anchored': tpStyle !== undefined }"
      :style="tpStyle"
      @mousedown.prevent
    >
      <div class="tp-row">
        <span class="tp-hint">挂到</span>
        <AppSelect
          :model-value="tpThesisId"
          :options="tpOptions"
          placeholder="选一个论点"
          width="240px"
          @update:model-value="tpThesisId = $event"
        />
      </div>
      <div class="tp-row">
        <span class="tp-hint">立场</span>
        <div class="tp-stances" role="group" aria-label="这条证据的立场">
          <button
            v-for="s in TP_STANCES"
            :key="s.value"
            type="button"
            class="tp-stance"
            :class="[s.tone, { on: tpStance === s.value }]"
            :aria-pressed="tpStance === s.value"
            @click.stop="tpStance = s.value"
          >
            {{ s.label }}
          </button>
        </div>
        <span class="tp-spacer"></span>
        <button class="tp-ok" type="button" :disabled="tpThesisId === '' || tpSaving" @click.stop="submitThesisEvidence">
          {{ tpSaving ? '挂着…' : '挂上' }}
        </button>
        <button class="tp-cancel" type="button" @click.stop="closeThesisPicker">取消</button>
      </div>
      <!-- 有实体但没有论点：说清怎么建，而不是给个空下拉让人猜 -->
      <p v-if="thesesStore.list.length === 0" class="tp-empty">
        还没有论点。先在「研究工作台 → 论点」里立一条，再回来挂证据。
      </p>
    </div>

    <!-- 研究事件悬浮入口：模块与自持状态（面板开合/外点关闭/Esc）见 ResearchFab.vue。
         与「文章追问」FAB 共用同一个可见条件（见 showReadingFabs）——两者同处右下角
         上下叠放，各自判断一旦出现分歧，就会留下一个悬空的按钮。
         `&& selectedArticle` 对运行时是冗余的（showReadingFabs 已含此项），作用是让
         模板里的 article 收窄为非空，省掉一处非空断言。 -->
    <ResearchFab v-if="showReadingFabs && selectedArticle" :article="selectedArticle" />

    <!-- 文章追问入口：与「研究事件」FAB 同处右下角、叠放其上方。
         会话状态、流式消费、外点关闭全部封装在组件内，此处只负责挂载与传入当前文章。 -->
    <ArticleChat v-if="showReadingFabs" :article="selectedArticle" :floating="!railShown" />

    <!-- 图片灯箱 -->
    <div class="lightbox" v-if="lightboxOpen" @click="lightboxOpen = false">
      <img :src="lightboxSrc" alt="图片预览" @click.stop />
    </div>

    <!-- 空状态：未选中文章时的引导页。
         ── Aurora 主视觉 ──
         旧版是一个 logo + 一句话 + 两个文字链接，视觉重量撑不起整块正文区，
         宽屏下读作"没加载出来"。现在改为有构图的主视觉：背后两团柔光、
         渐变描边的大圆徽、标题层级拉开的标题组，以及**带键帽的快捷入口卡**
         （快捷键是这款应用的核心操作方式，空态是唯一能从容教它的地方）。 -->
    <div class="empty-state" v-if="!selectedArticle">
      <!-- 只有标志、一句事实、三个入口。空态不需要"氛围"：
           它是用户还没选文章的那一秒，用柔光和渐变环去填充它，
           等于在用户最不需要装饰的时刻给装饰。 -->
      <AppLogo :size="40" />
      <p class="empty-title">{{ props.emptyTitle ?? '选一篇开始读' }}</p>
      <p class="empty-hint">{{ props.emptyHint ?? '左侧列表里挑一篇，或直接用下面的入口' }}</p>

      <!-- 快捷入口卡：三块，各带一个键帽。键帽用 <kbd> 语义，同时承担
           "这就是键盘上那个键"的视觉暗示——比写「按 Ctrl+K」更容易被记住。 -->
      <div class="es-cards">
        <button class="es-card" @click="readRandom" v-if="articlesStore.displayArticles.length > 0">
          <span class="es-card-ico">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"></polygon>
            </svg>
          </span>
          <span class="es-card-text">
            <span class="es-card-title">随机读一篇</span>
            <span class="es-card-desc">从列表随机打开一篇</span>
          </span>
        </button>

        <button class="es-card" @click="openCommandPalette">
          <span class="es-card-ico">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <circle cx="11" cy="11" r="7"></circle>
              <line x1="20" y1="20" x2="16.2" y2="16.2"></line>
            </svg>
          </span>
          <span class="es-card-text">
            <span class="es-card-title">搜索与命令</span>
            <span class="es-card-desc">跳转订阅源、切换视图</span>
          </span>
          <kbd class="kbd">{{ cmdKey }}K</kbd>
        </button>

        <button class="es-card" @click="refreshAll">
          <span class="es-card-ico">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="23 4 23 10 17 10"></polyline>
              <path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path>
            </svg>
          </span>
          <span class="es-card-text">
            <span class="es-card-title">刷新订阅源</span>
            <span class="es-card-desc">拉取所有源的最新文章</span>
          </span>
          <kbd class="kbd">R</kbd>
        </button>
      </div>

      <!-- 底部提示：指出还有更多入口，避免用户以为这就是全部 -->
      <p class="es-foot">按 <kbd class="kbd">?</kbd> 查看全部快捷键</p>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * 正文阅读栏组件（三栏布局的右列）
 *
 * # 职责
 * 本栏的**编排与阅读状态**：标题/meta、正文渲染（含高亮标注）、网页视图（iframe 内嵌）、
 * 图片灯箱、空状态引导，以及阅读进度的上报与恢复。逐块渲染已拆给四个子组件：
 * - `ContentToolbar.vue`：顶栏工具条（已读/收藏/标签/目录/译文/专注/导出/更多）；
 * - `ArticleSummaryCard.vue`：AI 摘要卡（含流式与骨架屏）；
 * - `ResearchFab.vue`：研究事件 FAB + 面板（自持开合与外点关闭）；
 * - `HighlightPalette.vue`：高亮调色板。
 * 本组件仍持有"决定别处渲染什么"的状态：`showTranslation`（原文/译文）与
 * `webViewUrl`（文章视图/网页视图），故工具条的这两个动作以事件回抛到这里。
 *
 * # 正文高亮
 * 逻辑整体收在 `composables/useHighlights.ts`（调色板状态、选区快照、标记渲染、
 * 增删确认），本组件只解构使用。两块与 DOM 事件强耦合的代码留在宿主：
 * `onContentClick` 里高亮块的删除分发（与链接 / 灯箱共用事件委托），以及切换
 * 文章 watcher 里的调色板复位与选区快照丢弃。
 *
 * # 与 Pinia store 的关系
 * - `useArticlesStore()`：selectedArticle、displayArticles、highlights、生成/收藏/已读/导出等行为；
 * - `useFeedsStore()`：getFeedName 映射、refreshFeeds（空状态"刷新"）；
 * - `useUiStore()`：focusMode（专注阅读模式开关）；
 * - `useSettingsStore()`：读 AI 摘要 / 翻译开关，决定是否自动发起请求；
 * - composable useHighlights()：正文高亮（选区捕获 / 标记渲染 / 增删确认）。
 */

import { ref, shallowRef, watch, computed, nextTick, onMounted, onUnmounted } from 'vue'
import AppLogo from '@/components/AppLogo.vue'
import ArticleChat from '@/components/ArticleChat.vue'
import ArticleSummaryCard from '@/components/ArticleSummaryCard.vue'
import ContentToolbar from '@/components/ContentToolbar.vue'
import AppSelect from '@/components/AppSelect.vue'
import HighlightPalette from '@/components/HighlightPalette.vue'
import HighlightNoteBubble from '@/components/HighlightNoteBubble.vue'
import ResearchFab from '@/components/ResearchFab.vue'
import ReadingRail from '@/components/ReadingRail.vue'
import OriginBar from '@/components/OriginBar.vue'
import { useHighlights, HIGHLIGHT_COLORS } from '@/composables/useHighlights'
import { useContextMenuStore } from '@/stores/contextMenu'
import { CTX_ICONS } from '@/utils/ctxIcons'
import { useArticlesStore } from '@/stores/articles'
import { useThesesStore, type EvidenceStance } from '@/stores/theses'
import { useToastStore } from '@/stores/toast'
import { useFeedsStore } from '@/stores/feeds'
import { useUiStore, RAIL_W_MAX, CONTENT_MIN_W } from '@/stores/ui'
import { useSettingsStore } from '@/stores/settings'
import { useOriginTrailStore } from '@/stores/originTrail'
import { formatFullDate } from '@/utils/format'
import { youtubeEmbedUrl } from '@/utils/videoEmbed'
import { collectTocItems, type TocItem } from '@/utils/articleToc'

/**
 * 空态文案（可选）
 *
 * 本组件被文章阅读与推荐流两个宿主复用：默认文案面向文章阅读（"左侧列表里挑一篇"），
 * 推荐流的列表在实体分组里、语境不同，宿主传自定义文案覆盖。视觉与布局不随文案变化。
 */
const props = defineProps<{
  /** 空态主标题；不传用阅读视图默认文案 */
  emptyTitle?: string
  /** 空态副提示；不传用阅读视图默认文案 */
  emptyHint?: string
}>()
import type { Article } from '@/types'


const articlesStore = useArticlesStore()
const feedsStore = useFeedsStore()
const uiStore = useUiStore()
const settingsStore = useSettingsStore()
/** 来源 store：只读 `current`，决定正文栏顶部是否显示「来源上下文栏」 */
const originTrail = useOriginTrailStore()
/** 正文容器引用：高亮标记要直接写进这段 v-html 渲染出的 DOM 里 */
const contentBodyRef = ref<HTMLElement | null>(null)

// ─── 阅读进度：滚动位置的上报与恢复 ────────────────────────────────────────────
//
// 滚动容器是 `.reading-scroll`（`.content-body` 只是被它滚动的内层 v-html 内容），
// 因此所有读写都落在这个元素上。三条规则值得说明：
// 1. **分母用「可滚距离」**（`scrollHeight - clientHeight`）而不是总高度——用总高度
//    会让长文永远滚不到 1.0，恢复时也会永远偏上；
// 2. **切换文章必须先存后取**：监听 `selectedArticle` 的 watcher 是 pre-flush 的，
//    回调触发时 DOM 还是旧正文，所以先 `flushProgress()`，再等 `nextTick` 之后的新
//    正文 `restoreProgress()`；
// 3. **切换窗口期屏蔽 scroll**：DOM 尚未换掉的那一小段时间里若触发滚动，会把旧文章
//    的位置误记到新文章上（靠 `progressSuppressed` 挡住）。

/** 进度上报的防抖间隔（毫秒）：scroll 是高频事件，写库必须降频 */
const PROGRESS_THROTTLE_MS = 800
/** 低于此比例视为"停在顶部"：既省掉 0 附近抖动产生的无意义写入，也让回到顶部不留残值 */
const PROGRESS_MIN_RATIO = 0.02

/** 正文滚动容器（`.reading-scroll`） */
const readingScrollRef = ref<HTMLElement | null>(null)

/** 待写库的进度，节流期间只保留最后一次 */
let pendingProgress: { id: number; ratio: number } | null = null
/** 防抖计时器句柄 */
let progressTimer: ReturnType<typeof setTimeout> | undefined
/** 切换文章期间为 true，屏蔽滚动上报 */
let progressSuppressed = false

/**
 * 计算当前滚动比例
 *
 * @returns 0.0–1.0 的比例；内容不足一屏（无可滚距离）时返回 0
 */
function currentProgress(): number {
  const el = readingScrollRef.value
  if (!el) return 0
  const scrollable = el.scrollHeight - el.clientHeight
  if (scrollable <= 0) return 0
  return Math.min(1, Math.max(0, el.scrollTop / scrollable))
}

/**
 * 立即把待写进度落库并取消防抖；无待写内容时是空操作
 *
 * 不 `await`：进度写库不该阻塞切文或卸载流程，store 内部已做静默失败。
 */
function flushProgress(): void {
  if (progressTimer !== undefined) {
    clearTimeout(progressTimer)
    progressTimer = undefined
  }
  const pending = pendingProgress
  pendingProgress = null
  if (!pending) return
  void articlesStore.setProgress(pending.id, pending.ratio)
}

/**
 * 当前文章的阅读进度（0–1），仅供顶部进度线可视化
 *
 * 与待写库的 pendingProgress 分开：这个值每帧变化、不落库，
 * 只驱动 `.read-rail` 的 scaleX。切文时先归零，恢复位置后再对齐。
 */
const readingRatio = ref(0)

/**
 * 滚动时记录比例并延迟上报
 *
 * 属于 `@scroll.passive` 处理器：**不得调用 `preventDefault`**，也不做重活，
 * 只算一次比例后交给防抖定时器。
 */
function onReadingScroll(): void {
  // 气泡是 fixed 定位、锚点只在打开时取一次，滚动后位置就错了；
  // 跟着滚需要每帧重算矩形，不如关掉——重新点一下高亮比追着跑准确。
  if (activeHighlight.value) {
    closeBubble()
    bubbleAnchor.value = null
  }
  // 调色板同理：它现在贴着鼠标落位，正文一滚，选中的那句话就跑掉了，
  // 再点色块等于给一段看不见的文字上色。收起即可，重新划选只多一步。
  if (showHighlightPalette.value) {
    // 二级面板也挂在调色板上，一起收（它自己会连带收起调色板）
    if (thesisPicker.value) closeThesisPicker()
    else cancelHighlight()
  }
  if (progressSuppressed) return
  const id = selectedArticle.value?.id
  if (id === undefined) return

  const ratio = currentProgress()
  readingRatio.value = ratio
  pendingProgress = { id, ratio: ratio < PROGRESS_MIN_RATIO ? 0 : ratio }
  if (progressTimer !== undefined) return
  progressTimer = setTimeout(() => {
    progressTimer = undefined
    flushProgress()
  }, PROGRESS_THROTTLE_MS)
}

/**
 * 按当前文章已存的进度恢复滚动位置，完成后解除上报屏蔽
 *
 * 用双 `requestAnimationFrame`：`v-html` 换成新正文后图片等元素才完成布局，
 * 只等 `nextTick` 时 `scrollHeight` 偏小，会把恢复位置算得偏上。
 */
async function restoreProgress(): Promise<void> {
  await nextTick()
  const apply = (): void => {
    const el = readingScrollRef.value
    const article = selectedArticle.value
    if (el && article) {
      const ratio = article.read_progress ?? 0
      const scrollable = el.scrollHeight - el.clientHeight
      // scrollable <= 0 表示正文不足一屏，本来就没有可恢复的位置
      el.scrollTop = ratio < PROGRESS_MIN_RATIO || scrollable <= 0 ? 0 : ratio * scrollable
    }
    // 恢复位置后同步顶部进度线，否则切到未读文章时进度线停在上一篇文章的位置
    readingRatio.value = el ? currentProgress() : 0
    progressSuppressed = false
  }
  requestAnimationFrame(() => requestAnimationFrame(apply))
}

/** 当前选中的文章 */
const selectedArticle = computed<Article | null>(() => articlesStore.selectedArticle)

/**
 * 内嵌视频播放地址：从文章链接提取 YouTube ID 构造受信 embed URL
 *
 * 不信正文 content——入库前 ammonia 白名单已把 RSSHub 的嵌入 iframe 剥掉
 * （见 utils/videoEmbed.ts 文件头）；link 字段不经净化，是唯一可靠信息源。
 * 非 YouTube 文章为 null，模板据此整体不渲染播放器。
 */
const videoEmbedUrl = computed(() =>
  selectedArticle.value ? youtubeEmbedUrl(selectedArticle.value.link) : null,
)

/** 当前文章的媒体附件 URL（无附件时为空串） */
const enclosureUrl = computed(() => {
  const a = selectedArticle.value
  const url = a?.enclosure_url ?? ''
  if (!url) return ''
  const t = a?.enclosure_type ?? ''
  // RSSHub YouTube 源的附件 mime 是 text/html、URL 是嵌入播放器地址——
  // 它既不是音频也不是可直接 <video> 播放的媒体文件，原样透出会落到下方
  // <audio> 分支渲染一个必然播不出的"播客音频"播放器。识别为可信 YouTube
  // 嵌入地址时整个抑制（该视频由上方 videoEmbedUrl 从 link 接管，同一个视频）。
  if (t.startsWith('text/html') && youtubeEmbedUrl(url)) return ''
  return url
})
/** 附件是否为视频（按 MIME 前缀判断，决定渲染 <video> 还是 <audio>） */
const enclosureIsVideo = computed(() => {
  const t = selectedArticle.value?.enclosure_type ?? ''
  return t.startsWith('video/')
})

/** 窄屏文章列表抽屉态（点击正文区视为想看列表） */
const showArticleList = ref(false)
/** 图片灯箱 */
const lightboxOpen = ref(false)
const lightboxSrc = ref('')
/** 网页视图内嵌 URL（空=文章视图） */
const webViewUrl = ref('')
/** 翻译目标语言（固定中文） */
const TARGET_LANG = '中文'
/** 正文区是否显示译文 */
const showTranslation = ref(false)
/**
 * 阅读区右下角悬浮入口是否显示（研究事件 FAB + 文章追问 FAB）
 *
 * **两个 FAB 必须由同一个条件驱动**：它们同处右下角、上下叠放，若各自判断，
 * 一旦条件出现分歧就会留下一个悬空的按钮。这也是它在宿主而非各 FAB 内部的原因
 * ——ResearchFab 自持面板与事件状态，但"显不显示"由这里统一裁决。
 * 三个隐藏条件各有原因：网页视图下按钮会压住 iframe 内容；专注模式追求零干扰；
 * 未选中文章时两者都没有作用对象。除此之外一律常驻——即便尚未提取事件也要露出入口，
 * 否则用户根本不会知道有研究事件、以及可以追问这回事。
 */
const showReadingFabs = computed(
  () => !!selectedArticle.value && !webViewUrl.value && !uiStore.focusMode
)

/* ─── 右侧参考栏（目录 / 笔记 / 追问）─────────────────────────────────────────
   为什么按**正文栏自身宽度**决定去留，而不是窗口宽度：
   参考栏宽度可拖拽（240–420，见 ui store 的 RAIL_W_*），正文列有 600px 的行宽
   目标。此前判据是"窗口 ≥ 1580"——那是按 300px 栏宽 + 默认列宽倒推出来的常量，
   栏一拖宽它就失效：1580 的窗口配 420 的栏，正文只剩 492，读起来是"能显示，
   但读不下去"。改量自身之后，"能不能放下"和"放下之后还剩多少"用的是同一个数。

   阈值用"栏宽上限 420 + 460"而不是"当前栏宽 + 460"：后者会让参考栏在自己被拖宽时
   消失——拖到临界值那一刻 railShown 变假，组件被卸载、拖拽中断，用户手上还在动，
   栏已经没了。用上限判定等于"这扇窗最宽时放不下就整体不出现"，与拖动无关。

   460 来自 ui store 的 CONTENT_MIN_W（与 App.vue 的列宽让位同一份数），
   不取 600：600 是行宽上限，用它的话把栏从 300 拖到 320 就让参考栏整个消失，
   读起来像"越拖越少"。

   用 ResizeObserver 而不是 resize 事件：栏宽是 flex 分配的结果，窗口、订阅栏、
   列表栏三者任一变化都会改变它，自己监听等于在别处复刻一遍布局计算。 */
/** 正文栏根元素：宽度观测对象 */
const columnRoot = ref<HTMLElement | null>(null)
/** 正文栏当前宽度（布局像素，不受界面缩放影响） */
const columnW = ref(0)
let columnRO: ResizeObserver | null = null

/**
 * 参考栏是否渲染
 *
 * 与 FAB 的可见条件**互斥**：有参考栏时追问停在栏里，右下角就不再画 FAB，
 * 否则同一份会话会有两个入口，且浮层会重新压住正文。
 *
 * `columnW` 首帧为 0，参考栏会晚一帧出现——ResizeObserver 首次回调在布局之后、
 * 绘制之前，Vue 的补丁也在同一帧的微任务里完成，实际看不出闪动。
 */
const railShown = computed(
  () =>
    columnW.value - RAIL_W_MAX >= CONTENT_MIN_W &&
    !!selectedArticle.value &&
    !webViewUrl.value &&
    !uiStore.focusMode
)

// 观测正文栏自身宽度：参考栏去留、以及"拖宽栏时正文还剩多少"都读这一个数
onMounted(() => {
  if (!columnRoot.value) return
  columnRO = new ResizeObserver(entries => {
    columnW.value = entries[0]?.contentRect.width ?? 0
  })
  columnRO.observe(columnRoot.value)
})

/**
 * 是否处于"摘要生成中"
 *
 * 摘要进度已移入摘要卡片内部展示，因此这里需要单独判断模式：
 * generating 为真且模式不是 translate 时即视为摘要生成中。
 *
 * @returns 正在生成摘要时返回 true
 */
const summaryGenerating = computed(
  () => articlesStore.generating && articlesStore.generatingMode !== 'translate'
)

/**
 * 是否处于"翻译生成中"
 *
 * 与 `summaryGenerating` 对称：同一个 `generating` 标志按 `generatingMode` 分流，
 * 二者互补（`generating && !summaryGenerating` 恒等于本式）。工具条的译文按钮据此
 * 置灰——此前该绑定误写成了裸标识符 `generating`，而模板作用域里并无此变量，
 * 于是"生成中禁用"从未生效，直到接入 `.vue` 类型检查才暴露。
 *
 * @returns 正在翻译时返回 true
 */
const translationGenerating = computed(
  () => articlesStore.generating && articlesStore.generatingMode === 'translate'
)

/**
 * 设置里的「AI 摘要」开关是否开启
 *
 * 缺省视为开启（与 seed 默认值 '1' 一致）。只约束**自动**生成：关掉之后
 * 打开文章不再自动发请求，用户仍可从「更多 → 重新生成摘要」手动触发。
 *
 * @returns 开启时返回 true
 */
const aiSummaryEnabled = computed(() => settingsStore.getSetting('ai_summary_enabled') !== '0')

/**
 * 设置里的「AI 翻译」开关是否开启
 *
 * 关掉之后工具条上的译文按钮置灰不可点，避免用户以为功能坏了。
 *
 * @returns 开启时返回 true
 */
const aiTranslationEnabled = computed(
  () => settingsStore.getSetting('ai_translation_enabled') !== '0'
)

/**
 * 标题区状态行是否需要显示
 *
 * 摘要进度已由卡片承载，故此处仅在"翻译中"或"出错"时显示，避免两处重复提示。
 *
 * @returns 需要显示状态行时返回 true
 */
const showToolbarAiStatus = computed(
  () => translationGenerating.value || !!articlesStore.aiError
)

/** 生成状态文字：根据当前生成模式显示不同提示 */
const aiStatusText = computed(() => {
  if (!articlesStore.generating) return ''
  const mode = articlesStore.generatingMode
  if (mode === 'translate') return '正在翻译中...'
  return '正在生成摘要...'
})

/**
 * 摘要的流式累积文本
 *
 * 三个条件缺一不可：正在生成摘要、增量已到达、增量属于当前这篇。
 * 最后一条用于"生成途中切换文章"——增量是全局累积的，
 * 不加文章归属判断就会把上一篇的摘要画到这一篇上。
 *
 * @returns 可供摘要卡片直接渲染的文本；条件不满足时为空串（走骨架屏分支）
 */
const streamingSummary = computed(() => {
  const a = selectedArticle.value
  if (!a) return ''
  if (articlesStore.streamingKind !== 'summary') return ''
  if (articlesStore.streamingArticleId !== a.id) return ''
  return articlesStore.streamingText
})

/**
 * 去掉 HTML 标签，只留可见文本（流式译文预览用）
 *
 * 流式过程中拿到的 HTML 必然是"半截的"——`<p`、`</di` 这类片段都可能出现，
 * 直接 v-html 会把这些碎片当文本渲染出来。预览阶段只求"能读、在动"，
 * 完成后整体换成后端消毒过的 HTML。
 *
 * @param html - 可能尚未闭合的 HTML 片段
 * @returns 去掉标签后的文本
 */
function stripTags(html: string): string {
  // 正则末尾的 `>?` 用于吃掉行尾那个还没闭合的 `<xxx`
  return html.replace(/<[^>]*>?/g, '')
}

/** 正在流式生成的译文增量（属于当前文章时才非空） */
const streamingTranslation = computed(() => {
  const a = selectedArticle.value
  if (!a) return ''
  if (articlesStore.streamingKind !== 'translate') return ''
  if (articlesStore.streamingArticleId !== a.id) return ''
  return articlesStore.streamingText
})

/** 正文实际渲染的 HTML：流式译文预览 / 原文 / 译文切换 */
const displayContent = computed(() => {
  const a = selectedArticle.value
  if (!a) return ''
  // 翻译进行中优先显示增量预览：否则用户点了「译文」却只能盯着原文，
  // 而译文其实正在一批批到达
  if (streamingTranslation.value) return stripTags(streamingTranslation.value)
  if (showTranslation.value && a.ai_translation) return a.ai_translation
  return a.content || a.summary
})

// ─── 正文目录（TOC）────────────────────────────────────────────────────────────
//
// 条目从**已渲染的正文 DOM** 里取（见 `utils/articleToc.ts` 文件头说明），
// 因此必须在 `nextTick` 之后再取：`v-html` 换成新正文之前，容器里还是上一篇的标题。

/**
 * 目录条目
 *
 * 用 `shallowRef` 而非 `ref`：条目里存的是 DOM 元素，交给 Vue 深度代理既没有
 * 必要，也可能让元素身份比较（`contains` / 观察器目标匹配）出现意外。
 */
const tocItems = shallowRef<TocItem[]>([])

/**
 * 从当前正文 DOM 重建目录条目
 *
 * @returns 无返回值；结果写入 `tocItems`
 */
function rebuildToc(): void {
  tocItems.value = collectTocItems(contentBodyRef.value, selectedArticle.value?.title ?? '')
}

// 正文高亮 composable 必须在本文件所有 watch 之前初始化：下方「切换文章」watch 带
// { immediate: true }，注册时会同步跑一次回调，回调里要写 showHighlightPalette /
// pendingSelection；若 useHighlights 在 watch 之后才解构，回调触发时这两个 const
// 尚处于 TDZ，会抛 "Cannot access 'X' before initialization"（见 devtools 报错）。
// contentBodyRef / displayContent 已在上方声明，此处依赖安全。
const {
  showHighlightPalette,
  palettePos,
  pendingSelection,
  activeHighlight,
  captureSelection,
  onContentMouseUp,
  createHighlight,
  cancelHighlight,
  openBubble,
  closeBubble,
  updateNote,
  removeHighlight
} = useHighlights({ contentBodyRef, displayContent })

/** 批注气泡的锚点矩形：点高亮时取一次即可，滚动时气泡直接关闭 */
const bubbleAnchor = ref<DOMRect | null>(null)

/** 选中文字后写批注：颜色固定黄色（批注靠角标识别，不靠底色） */
function annotateSelection(note: string) {
  void createHighlight('yellow', note)
}

/**
 * 从资料库「批注」档跳进来后，把目标高亮滚到眼前并闪一下
 *
 * # 为什么要重试而不是等一次 nextTick
 * 标记是脚本写进 DOM 的（`renderHighlightMarks`），它自己还要等
 * `highlights` 变化后的下一拍；而 `scrollIntoView` 又要求元素已经存在。
 * 这里按"每 60ms 找一次、最多 8 次"退让，比在组件之间传时序回调简单得多，
 * 也容忍了慢机器上的一次长任务。
 *
 * # 为什么不 await
 * 调用点在切文章的流程里，后面还跟着 AI 摘要；滚动是纯视觉，不该挡摘要。
 */
async function focusPendingHighlight(): Promise<void> {
  const id = articlesStore.focusHighlightId
  if (!id) return
  // 先取走：无论成功与否都只消费一次，否则之后每次切文章都会重复滚动
  articlesStore.focusHighlightId = null
  for (let attempt = 0; attempt < 8; attempt += 1) {
    await nextTick()
    const el = contentBodyRef.value?.querySelector<HTMLElement>(
      `mark[data-highlight-id="${id}"]`
    )
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'center' })
      el.classList.add('hl-flash')
      window.setTimeout(() => el.classList.remove('hl-flash'), 1200)
      return
    }
    await new Promise((resolve) => window.setTimeout(resolve, 60))
  }
}

/**
 * 已经在读这篇时，从资料库「批注」档点「回到原文」
 *
 * 那种情况下 `selectedArticle.id` 没变，上面那条切文章的 watcher 不会触发，
 * 于是只有 `focusHighlightId` 变了。这里补一次；换文章的情况**不能**在这里处理——
 * 那一刻 `highlights` 还是旧文章的，mark 尚未渲染，交给切文章流程里的调用更可靠。
 */
watch(
  () => articlesStore.focusHighlightId,
  (id) => {
    if (!id) return
    if (articlesStore.highlights.some((h) => h.id === id)) void focusPendingHighlight()
  }
)

/** 删除当前气泡对应的那条高亮 */
async function removeActiveHighlight() {
  const hit = activeHighlight.value
  if (!hit) return
  closeBubble()
  bubbleAnchor.value = null
  await removeHighlight(hit.id)
}

// ─── 正文右键菜单 ────────────────────────────────────────────────────────────

/** 右键菜单中央 store（全应用唯一实例） */
const contentCtx = useContextMenuStore()

/**
 * 正文右键：**只在有选区时**弹菜单
 *
 * # 为什么无选区不弹
 * 正文的整篇级动作（摘要 / 翻译 / 原文 / 专注）已经在工具条里排好了，
 * 右键再复述一遍等于两套入口维护同一个状态——迟早出现"工具栏说已生成、
 * 菜单里还能点生成"的分歧。没有选区时这里只吞掉原生菜单。
 *
 * # 为什么先收起调色板
 * 拖选后 mouseup 已经让调色板浮出来，它固定在工具条下方，正好与菜单第一项
 * 抢同一块屏幕。菜单里的「高亮所选」是重新唤出它的入口。
 *
 * @param e - contextmenu 事件
 * @returns 无返回值
 */
function onContentContextMenu(e: MouseEvent) {
  showHighlightPalette.value = false
  if (!captureSelection()) return
  const text = pendingSelection.value?.text ?? ''
  // 搜索词：把换行与连续空白折成单个空格，超长截断——FTS 查询串里塞进
  // 一整段话不会更快，只会更慢且命中更少
  const term = text.replace(/\s+/g, ' ').trim().slice(0, 40)
  contentCtx.open({
    scope: 'content',
    x: e.clientX,
    y: e.clientY,
    items: [
      { key: 'highlight', label: '高亮所选', icon: CTX_ICONS.highlight },
      { key: 'copy', label: '复制', icon: CTX_ICONS.copy },
      { key: 'sep-1', separator: true },
      { key: 'search', label: '搜索这个词', icon: CTX_ICONS.search, disabled: !term },
    ],
    actions: {
      // 只把调色板叫回来，颜色由用户点——「高亮所选」直接落一个默认色的话，
      // 用户会得到一个自己没选过的颜色，而且没法在同一个动作里改。
      // 落位沿用右键处：从菜单里叫回来的调色板出现在顶部会让人找不到它。
      highlight: () => {
        palettePos.value = { x: e.clientX, y: e.clientY }
        showHighlightPalette.value = true
      },
      copy: () => navigator.clipboard.writeText(text),
      search: () => {
        // 先切到阅读空间：搜索结果由 ArticleColumn 渲染，在推荐 / 复盘 /
        // 工作台下切了也看不见
        uiStore.setMainView('articles')
        articlesStore.search = term
        // 显式打一次后端 FTS：ArticleColumn 的 watch 不是 immediate，
        // 视图刚挂载时不会因初值触发
        void articlesStore.searchArticles(term)
      },
    },
  })
}

// ─── 挂到论点（阅读区的证据落点）────────────────────────────────────────────
/** 论点台账 store：面板要用它的列表与写入方法 */
const thesesStore = useThesesStore()
const toastStore = useToastStore()

/** 二级面板是否展开（false 时调色板只露「挂到论点」一个入口） */
const thesisPicker = ref(false)
/** 二级面板的落位（null = 走 CSS 默认的顶部居中） */
const tpPos = ref<{ left: number; top: number } | null>(null)
/** 选中的论点 ID（空串 = 未选，AppSelect 不吃 null） */
const tpThesisId = ref<string | number>('')
/** 立场：默认 `mixed`（存疑）。
 *  刻意不给 `support` 做默认——默认"支持"等于替用户往确认偏误上推一步，
 *  "存疑"是零承诺，必须用户主动点一次才能定性。 */
const tpStance = ref<EvidenceStance>('mixed')
const tpSaving = ref(false)

/** 立场档位：反驳在前，与详情页的分区顺序一致 */
const TP_STANCES: Array<{ value: EvidenceStance; label: string; tone: string }> = [
  { value: 'oppose', label: '反驳', tone: 'bad' },
  { value: 'mixed', label: '存疑', tone: 'mixed' },
  { value: 'support', label: '支持', tone: 'ok' },
]

/**
 * 论点下拉选项
 *
 * 只列未归档的论点：归档意味着"这条判断我不管了"，
 * 再往里挂证据是自相矛盾的。选项前缀带实体名，同实体多条判断时能区分。
 */
const tpOptions = computed(() =>
  thesesStore.list
    .filter((t) => t.status !== 'archived')
    .map((t) => ({
      value: t.id,
      label: `${t.entityName} · ${t.statement.length > 22 ? `${t.statement.slice(0, 22)}…` : t.statement}`,
    })),
)

/** 打开二级面板 */
/**
 * 二级面板的落位（`undefined` = 用 CSS 里的工具条下方居中）
 *
 * 量的是调色板实体的 `getBoundingClientRect`，而不是拿 `palettePos` 自己算：
 * 调色板可能因为贴近窗口下沿翻到鼠标上方，宽高也会随批注输入态变化，
 * 只有现量才对得上。
 */
const tpStyle = computed(() =>
  tpPos.value
    ? { left: `${tpPos.value.left}px`, top: `${tpPos.value.top}px` }
    : undefined
)

function openThesisPicker(e?: MouseEvent) {
  thesisPicker.value = true
  tpThesisId.value = ''
  tpStance.value = 'mixed'
  // 列表可能在两处都没加载过（用户开机就直奔阅读区）→ 打开时补一次
  if (thesesStore.list.length === 0) void thesesStore.loadList()

  const host = (e?.currentTarget as HTMLElement | null)?.closest<HTMLElement>(
    '.highlight-palette'
  )
  if (!host) {
    tpPos.value = null
    return
  }
  const r = host.getBoundingClientRect()
  // 左右各留 170px（面板半宽 + 边距），免得贴边时被窗口切掉
  const half = 170
  const left = Math.min(
    Math.max(r.left + r.width / 2, half),
    Math.max(half, window.innerWidth - half)
  )
  tpPos.value = { left, top: r.bottom + 8 }
}

/** 关闭二级面板，并把外层调色板一起收起（否则浮层挂着却无事可做） */
function closeThesisPicker() {
  thesisPicker.value = false
  tpPos.value = null
  tpThesisId.value = ''
  cancelHighlight()
}

/**
 * 把当前选区挂成一条证据
 *
 * # 为什么先建高亮再用高亮当证据
 * 后端的 `article` 类型快照取的是 title + summary，**不是选中的那段话**；
 * 只有 `highlight` 类型的快照才是选中文本。所以链路是
 * 选区 → `highlights_create`（颜色取 yellow，与普通高亮一致）→
 * `thesis_add_evidence(kind='highlight', ref_id=新高亮 id, stance)`。
 *
 * # 失败处理
 * 高亮成功但证据失败时会留下一条"孤儿高亮"——这是可接受的降级：
 * 用户至少保住了那段标记，且 toast 说明了原因，他可以从论点详情页补挂。
 *
 * @returns 无返回值；成功后收起浮层并提示
 */
async function submitThesisEvidence() {
  const article = selectedArticle.value
  const pending = pendingSelection.value
  if (!article || !pending || tpThesisId.value === '') return
  tpSaving.value = true
  try {
    const highlightId = await articlesStore.createHighlight(
      article.id,
      pending.text,
      '',
      'yellow',
      pending.start,
      pending.end
    )
    if (highlightId === null) {
      toastStore.show('高亮保存失败，证据没挂上')
      return
    }
    await thesesStore.addEvidence({
      thesisId: Number(tpThesisId.value),
      kind: 'highlight',
      refId: highlightId,
      stance: tpStance.value,
    })
    const label = tpStance.value === 'oppose' ? '反驳' : tpStance.value === 'mixed' ? '存疑' : '支持'
    toastStore.show(`已挂为${label}证据`)
    // 收起选区与浮层：留着蓝色选区会让人以为还要再做一步
    window.getSelection()?.removeAllRanges()
    thesisPicker.value = false
    tpThesisId.value = ''
    cancelHighlight()
  } catch (e) {
    toastStore.show(e instanceof Error ? e.message : String(e))
  } finally {
    tpSaving.value = false
  }
}

// 正文变化 = 换了文章或切了原文/译文，两种情况都要按新正文重取目录
watch(
  displayContent,
  () => {
    nextTick(rebuildToc)
  },
  { immediate: true }
)

// 注：原先这里还有一条"切文章收起目录浮层"的 watcher——目录浮层的开合态已随
// ContentToolbar 走，收起由该组件自己的切文章 watcher 负责，宿主不再穿透。

/** 由 feed_id 反查订阅源名称 */
function getFeedName(feedId: number): string {
  const feed = feedsStore.feeds.find(f => f.id === feedId)
  return feed ? feed.name : `Feed ${feedId}`
}

/**
 * 切换译文
 *
 * 首次点击时先请求翻译再切到译文视图；已有译文则直接在原文 / 译文之间来回切。
 * 设置里关掉「AI 翻译」时按钮已禁用，这里只做一道兜底判断。
 *
 * @returns 无返回值；副作用为更新 `showTranslation` 或触发一次翻译
 */
async function toggleTranslation() {
  if (!selectedArticle.value) return
  if (showTranslation.value) { showTranslation.value = false; return }
  if (!aiTranslationEnabled.value) return
  if (!selectedArticle.value.ai_translation) {
    try {
      await articlesStore.generateTranslation(selectedArticle.value.id, 'agnes', TARGET_LANG)
    } catch (e) {
      // 具体原因由 store 写入 aiError，标题区会展示出来
      console.error('[ContentColumn] 翻译失败:', e)
    }
  }
  if (selectedArticle.value.ai_translation) showTranslation.value = true
}

/**
 * 在正文区域内嵌打开原文（iframe 网页视图）
 *
 * 由工具条的「更多 → 打开原文」触发；"更多"菜单自身的收起是工具条的内部状态，
 * 由工具条负责，这里只管切换本栏的网页视图。
 */
function openUrl() {
  const url = selectedArticle.value?.link
  if (!url || !/^https?:\/\//i.test(url)) return
  webViewUrl.value = url
}
/** 关闭网页视图 */
function closeWebView() { webViewUrl.value = '' }

/** 正文点击委托：内嵌打开链接 / 图片灯箱 */
function onContentClick(e: MouseEvent) {
  const target = e.target as HTMLElement

  // 高亮块：点击打开批注气泡（看 / 改 / 删都在里面）。
  // 判断放在最前面——高亮块可能落在链接或图片上，若先处理链接就会把"看批注"
  // 变成"打开原文/放大图"。早先这里直接弹删除确认，那是只有高亮没有批注时的做法。
  const mark = target.closest('mark[data-highlight-id]') as HTMLElement | null
  if (mark) {
    e.preventDefault()
    e.stopPropagation()
    bubbleAnchor.value = mark.getBoundingClientRect()
    openBubble(Number(mark.dataset.highlightId))
    return
  }
  // 点正文空白处收起气泡（点在工具条/侧栏上不处理，避免抢掉它们的点击）
  if (activeHighlight.value) closeBubble()

  const anchor = target.closest('a')
  if (anchor) {
    e.preventDefault(); e.stopPropagation()
    const href = anchor.getAttribute('href') || ''
    if (/^https?:\/\//i.test(href)) webViewUrl.value = href
    return
  }
  if (target.tagName === 'IMG') {
    e.stopPropagation()
    const img = target as HTMLImageElement
    lightboxSrc.value = img.currentSrc || img.src
    lightboxOpen.value = true
  }
}

/** 空状态：随机读一篇 */
function readRandom() {
  const list = articlesStore.displayArticles
  if (list.length === 0) return
  const pick = list[Math.floor(Math.random() * list.length)]
  articlesStore.selectArticle(pick.id)
  showArticleList.value = false
}
/** 空状态：刷新全部 */
async function refreshAll() {
  try {
    await feedsStore.refreshFeeds()
    await articlesStore.loadArticles(feedsStore.selectedFeed?.id ?? null)
  } catch (e) {
    console.error('刷新失败:', e)
  }
}

/**
 * 快捷键修饰键的展示字符
 *
 * macOS 用 ⌘、其它平台用 Ctrl：空态卡上的键帽要写得和用户手上那个键一致，
 * 否则提示本身就是一次误导。
 */
const cmdKey = /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent) ? '⌘' : 'Ctrl+'

/**
 * 打开命令面板（空态"搜索与命令"卡的点击入口）
 *
 * # 为什么要发合成键盘事件
 * `CommandPalette` 的开关是组件内部状态，唯一入口是它自己挂在 window 上的
 * `Ctrl/⌘+K` 监听，没有对外方法、也没有 store 状态可以拨。
 * 三条路里：把开关提升到 store 属过度设计（弹窗还能用 Esc/遮罩自关，状态会发散）；
 * 再加一个 `open-command-palette` 事件要在弹窗里维护第二条判定分支（易与键盘路径
 * 不同步）；合成事件最省且**天然复用同一条判定逻辑**——所见即所按。
 *
 * @returns 无返回值；副作用为派发一次 keydown
 */
function openCommandPalette() {
  const isMac = /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent)
  window.dispatchEvent(
    new KeyboardEvent('keydown', {
      key: 'k',
      ctrlKey: !isMac,
      metaKey: isMac,
      bubbles: true,
      cancelable: true
    })
  )
}

/** 切换文章时重置随文章清除的视图态，并自动触发摘要生成 */
watch(
  () => selectedArticle.value?.id,
  async () => {
    // 先落盘上一篇的进度、再屏蔽上报：本 watcher 是 pre-flush 触发的，
    // 此刻 DOM 仍是旧正文，scrollTop 才代表上一篇真实的阅读位置。
    // 顺序不能颠倒——先屏蔽会把上一篇的进度一起挡掉。
    flushProgress()
    progressSuppressed = true

    // 先重置状态。工具条（更多菜单 / 标签浮层 / 目录浮层）与调色板各自的
    // 内部态由它们自己随文章切换重置——这里的"随文章变化"归各自所有者维护，
    // 宿主不再穿透去改别人的状态。
    articlesStore.aiError = null
    showTranslation.value = false
    webViewUrl.value = ''
    showHighlightPalette.value = false
    // 挂到论点的二级面板同理：留着它挂的就是上一篇的选区
    thesisPicker.value = false
    tpThesisId.value = ''
    tpPos.value = null
    // 丢弃上一篇文章的选区快照：留着会把高亮建到新文章上
    pendingSelection.value = null
    // 批注气泡同理：它显示的是上一篇的引文，留着会让人以为这句话在新文章里
    closeBubble()
    bubbleAnchor.value = null
    // 清空上一篇文章的高亮：留着会让新文章的相同文字短暂地被标黄
    articlesStore.highlights = []

    if (!selectedArticle.value) {
      // 回到空态：没有正文也没有可恢复的位置，直接解除上报屏蔽，
      // 否则 progressSuppressed 会一直为 true，之后所有滚动都不再记录
      progressSuppressed = false
      return
    }

    // 恢复上一篇存的滚动位置。不 await：恢复要等两帧 rAF，而下面的高亮加载与
    // 摘要生成不必等它；恢复完成后由 restoreProgress 自己解除上报屏蔽。
    void restoreProgress()

    // 异步加载高亮（加载完由下面的 watch 负责把它们画进正文）
    await articlesStore.loadHighlights(selectedArticle.value.id)
    // 从资料库「批注」档点进来时，正文渲染完要把那条高亮滚到眼前
    void focusPendingHighlight()

    // 重新检查状态（防止在 loadHighlights 期间状态变化）
    const currentArticle = selectedArticle.value
    if (currentArticle.has_ai_summary || articlesStore.generating) return
    // 设置里关掉了「AI 摘要」就不再自动发请求——这是用户明确表达的"不要替我花额度"，
    // 手动入口（更多菜单 → 重新生成摘要）不受此限制
    if (!aiSummaryEnabled.value) return

    try {
      await articlesStore.generateSummary(currentArticle.id)
    } catch (e) {
      // 失败原因由 store 写入 aiError，标题区会显示出来，这里只需留痕
      console.error('[ContentColumn] 摘要生成失败:', e)
    }
  },
  { immediate: true } // 立即执行一次，确保初始状态也能触发
)

// 卸载时把最后一次进度落盘：否则丢掉的正是"最后读到的位置"，
// 而它恰恰是最有价值的那一次记录。
// （组件内的临时提示定时器已随各自的功能搬去 ContentToolbar.vue，本组件不再持有 setTimeout 句柄。）
onUnmounted(() => {
  columnRO?.disconnect()
  columnRO = null
  flushProgress()
})

// ─── 正文高亮 ────────────────────────────────────────────────────────────────
//
// 选区捕获、标记渲染、增删确认等逻辑整体收在 composables/useHighlights.ts；
// 这里只解构出模板与点击委托用到的状态和处理器。两块与 DOM 事件强耦合的代码
// 留在宿主：onContentClick 里的删除分发（与链接 / 灯箱共用事件委托），以及
// 上方切换文章 watcher 里的调色板复位与选区快照丢弃。
// 注：useHighlights() 的解构已上移到「切换文章」watch 之前（见该 watch 上方注释），
// 避免 immediate watcher 同步触发时访问到尚处 TDZ 的 showHighlightPalette / pendingSelection。

</script>

<style scoped>
.content-column {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
  /* 正文区用 --read-bg 而非 --surface：深色下必须比侧栏更暗一档，
     让阅读区"沉"到界面之下。正文面积是侧栏三倍，与侧栏同色会显得整块贴脸。
     这里也刻意**不叠浮层表面**——任何透光与装饰在正文面积上都会放大三倍，
     长文阅读时文字底下有明暗在动。 */
  background: var(--read-bg);
  color: var(--read-fg);
  height: 100%;
  /* 定位上下文：研究事件悬浮按钮（.research-fab-wrap）以此为基准固定在右下角 */
  position: relative;
  /* 本栏是壳内最右分区；外壳满窗后无圆角，这里也不画 */
  border-radius: 0 var(--shell-r) var(--shell-r) 0;
}

.content {
  flex: 1;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: transparent;
}
/* 参考栏正在右缘显示时，正文一侧让出等宽空间。
   让位用 padding-right 而不是把参考栏排进流里：`box-sizing: border-box` 或
   flex 子项都不会改变"max-width + margin:auto 以内容盒为基准"这条，标题与
   正文因此在同一块内容盒里居中，对齐由布局引擎保证，不靠手算差值。 */
.content.has-rail {
  padding-right: var(--read-rail-w);
}

/* ── 阅读进度线 ──────────────────────────────────────────────
   进度为 0 时 opacity:0（整条淡出）；一旦开始滚动就以 80ms 线性跟随，
   线性是刻意的：进度条用缓动会"追不上手指"，读起来像延迟。 */
.read-rail {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 2px;
  z-index: 40;
  pointer-events: none;
  transition: opacity var(--m-state) var(--m-ease-out);
}
.read-rail.idle {
  opacity: 0;
}
.read-rail span {
  display: block;
  height: 100%;
  background: var(--primary);
  transform-origin: left center;
  transition: transform 0.08s linear;
  /* 末端一点微光：让"读到哪"有一个可读的尖，而不是一条均匀的色带 */
  box-shadow: 0 0 6px color-mix(in srgb, var(--primary) 55%, transparent);
}

.content-head {
  padding: var(--sp-4) 0;
  flex-shrink: 0;
  border-bottom: 1px solid var(--border);
  /* 与 .content-column 同一底色：正文区是纸面而非浮层，这层若留 --surface 会在
     深色下与容器不同色，凭空多出一条分界 */
  background: var(--read-bg);
  max-width: var(--read-max);
  margin: 0 auto;
  width: 100%;
}
.content-title {
  font-size: calc(24px * var(--reading-scale, 1));
  font-weight: 600;
  /* 与正文同一个墨色。纸上若标题走中性黑、正文走暖黑，两种黑并排会显得标题"发灰"。 */
  color: var(--read-fg);
  margin-bottom: var(--sp-15);
  line-height: 1.4;
  /* 不加负字距：拉丁标题收紧是对的（字形自带侧距），中文标题收紧则字形互相挤压，
     24px 上尤其明显。这里的文章标题以中文为主，所以放弃那 0.02em。 */
  font-family: var(--reading-font, inherit);
}
.content-meta {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
  /* 只保留下方留白，不再自带分隔线：
     外层 .content-head 底部已有一条 border-bottom，两条线相距十几像素会显得重复割裂。
     14px 的作用是让元信息文字与那条外层分隔线之间留出呼吸间距。 */
  padding-bottom: var(--sp-35);
}
/* 媒体附件播放器：标题与正文之间常驻一块，边读边听；与正文同一最大宽度、居中。 */
.enclosure-player {
  max-width: var(--read-max);
  width: 100%;
  margin: 0 auto;
  padding: var(--sp-2) 0;
  flex-shrink: 0;
}
.ep-label {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  font-size: var(--fs-sm);
  color: var(--text-secondary);
  margin-bottom: var(--sp-1);
}
.ep-label svg {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  color: var(--primary);
}
.enclosure-player audio,
.enclosure-player video {
  width: 100%;
  max-height: 320px;
  border-radius: var(--r-md);
  background: var(--fill);
}
/* 内嵌视频播放器：与附件播放器同构（同宽、居中、常驻），16:9 自适应容器。
   标签复用 .ep-label；src 是前端从文章链接构造的受信地址（utils/videoEmbed.ts），
   sandbox / allow 在模板中显式声明，只给播放器必要的能力。 */
.embed-player {
  max-width: var(--read-max);
  width: 100%;
  margin: 0 auto;
  padding: var(--sp-2) 0;
  flex-shrink: 0;
}
.embed-iframe {
  width: 100%;
  aspect-ratio: 16 / 9;
  border: 0;
  border-radius: var(--r-md);
  background: var(--fill);
  display: block;
}
.content-source { color: var(--primary); }
.content-time, .content-author { color: var(--text-tertiary); }

.ai-status {
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
  font-style: italic;
  margin-top: var(--sp-2);
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.ai-status.is-generating {
  color: var(--primary);
}

.ai-status-text {
  white-space: nowrap;
}
.ai-status.error {
  color: var(--primary-text);
  background: var(--primary-tint);
  border: 1px solid var(--primary);
  border-radius: var(--r-sm);
  padding: var(--sp-05) var(--sp-15);
  font-style: normal;
}
.ai-err-ico { width: 15px; height: 15px; flex-shrink: 0; margin-right: var(--sp-1); font-style: normal; }

.content-body-area {
  flex: 1;
  min-height: 0;
  position: relative;
  display: flex;
}
.reading-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  /* 同 .feed-list：恒定预留滚动条槽位。正文短到不满一屏时滚动条不出现，
     长文时出现——没有 stable 的话，切文章时居中的阅读列会左右移半个滚动条。 */
  scrollbar-gutter: stable;
  /* 与两个列表同理：补一个滚动条等宽的左侧内边距，
     否则居中阅读列（--read-max）在扣除滚动条后会整体左偏半个滚动条宽度 */
  padding-left: var(--sb-w, var(--sp-1));
}

.content-body {
  overflow-x: auto;
  padding: var(--sp-5) 0;
  max-width: var(--read-max);
  margin: 0 auto;
  font-size: calc(16px * var(--reading-scale, 1));
  line-height: 1.8;
  /* 正文文字色走 --read-fg：它在深色下比 --text-primary 略暗一档，
     大段正文用主色会偏亮偏累。标题等强调层级仍用 --text-primary。 */
  color: var(--read-fg);
  word-wrap: break-word;
  overflow-wrap: break-word;
  font-family: var(--reading-font, inherit);
}
.content-body :deep(p) { margin: 0 0 var(--sp-4); line-height: 1.85; }
/* 标题刻意用 --text-primary 而非 --read-fg：正文已降到略暗的一档，
   标题再与之同色会失去层级。h5/h6 用 secondary，是正文与标题之间的过渡层。
   2026-11-26 层级修复：正文提到 16px 后，h3（原 15px）反而小于正文、h2 只比
   正文大 1px——现在 h2 = 17px/600、h3 = 16px/600（与正文同大，靠字重区分）、
   h4 = 15px，恢复"标题不小于正文"的底线。 */
.content-body :deep(h1) { font-size: var(--fs-2xl); font-weight: 600; line-height: 1.3; margin: var(--sp-6) 0 var(--sp-3); color: var(--read-fg); }
.content-body :deep(h2) { font-size: var(--fs-lg); font-weight: 600; margin: var(--sp-5) 0 var(--sp-15); color: var(--text-primary); }
.content-body :deep(h3) { font-size: calc(16px * var(--reading-scale, 1)); font-weight: 600; margin: var(--sp-4) 0 var(--sp-2); color: var(--text-primary); }
.content-body :deep(h4) { font-size: var(--fs-base); font-weight: 600; margin: var(--sp-35) 0 var(--sp-05); color: var(--text-primary); }
.content-body :deep(h5), .content-body :deep(h6) { font-size: var(--fs-sm); font-weight: 600; margin: var(--sp-3) 0 var(--sp-05); color: var(--text-secondary); }
.content-body :deep(strong), .content-body :deep(b) { font-weight: 600; color: var(--text-primary); }
.content-body :deep(em), .content-body :deep(i) { font-style: italic; }
.content-body :deep(a) { color: var(--primary); text-decoration: none; border-bottom: 1px solid var(--primary-tint); }
.content-body :deep(a:hover) { border-bottom-color: var(--primary); }
.content-body :deep(ul), .content-body :deep(ol) { margin: 0 0 var(--sp-35); padding-left: 22px; }
.content-body :deep(li) { margin-bottom: var(--sp-05); }
.content-body :deep(blockquote) {
  border-left: 3px solid var(--primary);
  margin: 18px 0;
  color: var(--text-secondary);
  background: var(--fill);
  border-radius: 0 var(--r-lg) var(--r-lg) 0;
  padding: var(--sp-3) 18px;
  font-size: 0.95em;
  line-height: 1.7;
}
.content-body :deep(img) { max-width: 100%; width: auto; height: auto; display: block; border-radius: var(--r-sm); margin: var(--sp-2) 0; }
.content-body :deep(hr) { border: none; border-top: 1px solid var(--border); margin: var(--sp-5) 0; }
.content-body :deep(code) { font-family: 'Menlo', 'Consolas', monospace; font-size: 0.9em; background: var(--fill); padding: var(--sp-025) 5px; border-radius: var(--r-sm); color: var(--text-primary); }
.content-body :deep(pre) { background: var(--fill); padding: var(--sp-35) var(--sp-4); border-radius: var(--r-md); overflow-x: auto; margin: 0 0 var(--sp-35); font-size: 0.9em; line-height: 1.5; }
.content-body :deep(pre) :deep(code) { background: none; padding: 0; }
.content-body :deep(table) { width: 100%; border-collapse: collapse; margin: 0 0 var(--sp-35); font-size: 0.95em; }
.content-body :deep(th), .content-body :deep(td) { border: 1px solid var(--border); padding: var(--sp-2) var(--sp-15); text-align: left; }
.content-body :deep(th) { background: var(--fill); font-weight: 500; }

.webview-wrap {
  position: absolute;
  inset: 0;
  z-index: 10;
  /* 与文章视图同一底色：iframe 本身已用 --page-canvas（恒白，网页自身假定白底），
     这层只是加载时的底衬，不该在深色下与文章视图不同色。 */
  background: var(--read-bg);
  display: flex;
  flex-direction: column;
}
.webview-iframe { flex: 1; width: 100%; height: 100%; border: 0; background: var(--page-canvas); }
.webview-back {
  position: absolute;
  left: 12px;
  top: 12px;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  padding: var(--sp-05) var(--sp-15);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  color: var(--text-primary);
  font-size: var(--fs-sm);
  font-family: inherit;
  cursor: pointer;
  box-shadow: var(--shadow-sm);
}
.webview-back:hover { border-color: var(--primary); color: var(--primary); }
.webview-back svg { width: 15px; height: 15px; flex-shrink: 0; }

.lightbox {
  position: fixed;
  inset: 0;
  z-index: 2000;
  background: var(--scrim-heavy);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--sp-10);
  cursor: zoom-out;
  animation: lightboxIn 0.15s ease;
}
@keyframes lightboxIn { from { opacity: 0; } to { opacity: 1; } }
.lightbox img { max-width: 100%; max-height: 100%; object-fit: contain; border-radius: var(--r-md); box-shadow: var(--shadow-pop); cursor: default; }

/* 空状态：标志 + 一句事实 + 三个入口，居中。
   视觉重量由**留白**承担而不是装饰：这一块占满正文栏，
   只要边距给足，logo 与标题自然读作"这里在等你选"。
   宽度上限交给 .es-cards（520px）——铺满整宽会让标题与卡片之间空出一大条。 */
.empty-state {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  color: var(--text-tertiary);
  padding: var(--sp-10) var(--sp-6);
  text-align: center;
}
.empty-state > :deep(.app-logo) { margin-bottom: var(--sp-4); }
/* 柔光层与渐变徽章环已删除。
   那里是两团 380/320px 的径向色斑 + 一个 84px 的跨色相渐变圆环（mask 挖空）。
   在"还没选文章"的一瞬间铺两块彩光，是典型的用装饰填空白——
   而这块界面真正缺的是留白，不是光。 */

.empty-title {
  font-size: var(--fs-xl);
  font-weight: 500;
  line-height: 1.3;
  margin-bottom: var(--sp-1);
  color: var(--text-primary);
}
.empty-hint {
  font-size: var(--fs-md);
  color: var(--text-tertiary);
  margin-bottom: var(--sp-6);
  max-width: 34em;
}

/* 入口卡容器：单列 520px。
   单列而非三列——正文栏宽度随窗口变化，三列在 620px 时描述文字会被压成两行。 */
.es-cards {
  display: flex;
  flex-direction: column;
  gap: var(--sp-15);
  width: 100%;
  max-width: 520px;
}
.es-card {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
  width: 100%;
  padding: var(--sp-3) var(--sp-35);
  border-radius: var(--r-lg);
  border: 1px solid var(--border);
  background: var(--surface);
  cursor: pointer;
  font-family: inherit;
  text-align: left;
  transition: border-color var(--dur) var(--ease), background var(--dur) var(--ease);
}
/* hover：描边换成身份色 + 上浮 1px + 带主色的微投影。
   三层同时变化才读得出"这张卡是活的"；只改底色在浅色面上几乎看不见。 */
/* hover：描边加深一档 + 底色抬一档。不上浮、不加光环——
   这两张卡是空态里的三个平级入口，谁都不该在悬停时"跳"起来。 */
.es-card:hover {
  border-color: color-mix(in srgb, var(--text-primary) 22%, transparent);
  background: var(--surface-muted);
}
.es-card:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 2px;
}
.es-card:active { transform: scale(0.99); }

.es-card-ico {
  flex-shrink: 0;
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: var(--r-md);
  background: var(--primary-soft);
  color: var(--primary-text);
}
.es-card-ico svg { width: 16px; height: 16px; }
.es-card-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.es-card-title {
  font-size: var(--fs-md);
  font-weight: 500;
  color: var(--text-primary);
}
.es-card-desc {
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 键帽样式已提到全局 `.kbd`（styles.css）：空态、命令面板、快捷键提示
   三处都要用，留在组件里必然长出三份走样的副本。 */

/* 矮窗口：内容可能超出视口，改为顶部对齐（否则徽章会被压扁或溢出被裁） */
@media (max-height: 640px) {
  .empty-state { justify-content: flex-start; overflow-y: auto; }
}

/* 移动端：正文占满 */
@media (max-width: 768px) {
  .content-column { width: 100%; min-width: 0; }
}

/* ─── 高亮条目的样式（标记由脚本注入到 v-html 的正文内） ─── */
.content-body :deep(mark[data-highlight-id]) {
  cursor: pointer;
  border-radius: 2px;
  padding: 0 var(--sp-025);
  /* 高亮块内文字用固定的深色：浅底上若沿用暗色主题的浅色文字会看不清 */
  color: var(--hl-fg);
  outline: 1px dashed transparent;
  transition: outline 0.15s;
}
.content-body :deep(mark[data-highlight-id]:hover) {
  outline: 1px dashed currentColor;
}
.content-body :deep(mark[data-hl-color="yellow"]) { background: var(--hl-yellow); }
.content-body :deep(mark[data-hl-color="green"]) { background: var(--hl-green); }
.content-body :deep(mark[data-hl-color="blue"]) { background: var(--hl-blue); }
.content-body :deep(mark[data-hl-color="pink"]) { background: var(--hl-pink); }

/* 有批注的高亮：右上角一个小三角。
   批注是"我写过东西"的证据，不该只能靠点开才知道。用 border 画三角而不是
   加伪元素里的字符——字符会参与行高与换行计算，在长文里可能把某一行挤歪。 */
.content-body :deep(mark[data-has-note]) {
  border-top: 4px solid var(--primary);
  border-right: 4px solid transparent;
  box-decoration-break: clone;
  -webkit-box-decoration-break: clone;
}

/* 从右栏批注清单跳回正文时的短暂提示：滚动结束时用户未必看得出落在哪一句 */
.content-body :deep(mark.hl-flash) {
  outline: 2px solid var(--primary);
  outline-offset: 2px;
}

/* ═══ 挂到论点：调色板里的入口 ═══ */
.palette-thesis {
  border: none;
  background: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--primary);
  padding: var(--sp-1) var(--sp-05);
  border-radius: var(--r-sm);
  /* 常驻可聚焦：键盘 Tab 到它时要有可见焦点环，不能只靠 hover */
  outline: none;
}
.palette-thesis:hover { background: var(--primary-tint); }
.palette-thesis:focus-visible {
  box-shadow: 0 0 0 2px var(--primary);
}

/* ═══ 挂到论点：二级面板 ═══
   位置在调色板正下方（不重叠），宽度自适应内容；
   z-index 高于调色板，否则下拉浮层会被它盖住。 */
.thesis-picker {
  position: absolute;
  top: 96px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 102;
  display: flex;
  flex-direction: column;
  gap: var(--sp-15);
  padding: var(--sp-15) var(--sp-3);
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--r-lg);
  box-shadow: var(--shadow-hover);
  min-width: 380px;
  max-width: min(560px, 92%);
}
/* 调色板跟鼠标走时，面板改由行内 left/top 定位到它正下方 */
.thesis-picker.is-anchored {
  position: fixed;
  top: auto;
  transform: translateX(-50%);
}
.tp-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.tp-hint {
  flex-shrink: 0;
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
  width: 28px;
}
.tp-spacer { flex: 1 1 auto; }
.tp-stances {
  display: flex;
  gap: 2px;
  padding: 2px;
  background: var(--fill);
  border-radius: var(--r-md);
}
.tp-stance {
  border: none;
  background: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-sm);
  padding: 2px var(--sp-15);
  border-radius: var(--r-sm);
  color: var(--text-secondary);
}
/* 选中态才上色：三个按钮常年带色会让人以为已经选好了 */
.tp-stance.on { background: var(--surface); font-weight: 500; }
.tp-stance.on.bad { color: var(--danger-text); }
.tp-stance.on.mixed { color: var(--warning-text); }
.tp-stance.on.ok { color: var(--success-text); }
.tp-ok {
  border: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-sm);
  font-weight: 500;
  padding: var(--sp-1) var(--sp-3);
  border-radius: var(--r-sm);
  background: var(--primary);
  /* 紫底白字是全局主按钮的既有惯例（styles.css 里 .btn-primary 同款）；
     `--on-primary` 这个令牌并不存在，写上去会静默回退，干脆直接给值 */
  color: #fff;
}
.tp-ok:disabled { opacity: 0.45; cursor: not-allowed; }
.tp-cancel {
  border: none;
  background: none;
  cursor: pointer;
  font-family: inherit;
  font-size: var(--fs-sm);
  color: var(--text-tertiary);
  padding: var(--sp-1) var(--sp-05);
}
.tp-cancel:hover { color: var(--text-primary); }
.tp-empty {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: 1.5;
  color: var(--text-tertiary);
}
</style>
