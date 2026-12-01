<script lang="ts">
/**
 * 模块级聚合缓存
 *
 * 必须挂在模块作用域而不能放 `<script setup>` 顶层：setup 顶层代码随组件实例
 * 重建，从推荐切走再回来时实例是全新的，实例级变量已归零——那正是
 * "返回后重新聚合"体验问题的根源。模块在应用生命周期内常驻，跨视图切换存活。
 *
 * 缓存失效策略：回溯天数一致即视为可复用（评分结果未过期到影响阅读体验，
 * 用户想要最新数据走「刷新」按钮，这是显式动作）。
 *
 * 类型用局部结构声明而非 import type：`<script>` 与 `<script setup>` 会被
 * 合并编译，两侧 import 同名类型会报 TS2300 重复标识符；结构兼容即可直接赋值。
 */
interface CachedGroup {
  entity: string
  entity_type: string
  articles: unknown[]
}

let recommendCache: {
  days: number
  groups: CachedGroup[]
  /** 离开时被折叠的实体集合：返回时原样恢复折叠状态 */
  collapsed: string[]
  scrollTop: number
} | null = null
</script>

<script setup lang="ts">
/**
 * 智能推荐流（主屏内容模式之一）
 *
 * # 布局（与文章阅读完全同构）
 * 文章列表栏 + 正文栏两栏，区别只在于：没有订阅栏，列表按「关注实体」分组
 * 折叠展示。条目直接复用阅读视图的 `ArticleListItem`（同一份行样式：未读字重、
 * 悬停偏好按钮、缩略图），点条目 → 正文栏**原地**渲染全文（复用 `ContentColumn`）。
 *
 * # 选中态即全局阅读态
 * 不维护本地 selectedId：选中 = `articlesStore.selectedArticle`（与文章阅读
 * 共享同一份状态）。选中走 `selectArticle`（合并"写选中态 + 落库已读"的正式入口，
 * 与 ArticleColumn 的 handleSelectArticle 同一条路径）。
 *
 * # 加载态 = 阅读同款骨架屏
 * 评分是秒级慢步骤：列表栏在加载期间铺 `ArticleListSkeleton`（与阅读视图切源
 * 时完全同一套加载语态），正文栏维持常规空态。不用遮罩——阅读从不遮挡列表，
 * 同一应用不允许出现第二种加载表达。
 *
 * # 数据来源
 * 后端 `recommend_feed(days, threshold)` 组合命令（评分 + 分组查询一步完成）。
 * SQL 保证组内 `entity_score DESC, published_at DESC`，前端不重排。
 */
import { ref, watch, onMounted, onBeforeUnmount, nextTick } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useArticlesStore } from '@/stores/articles'
import { useUiStore } from '@/stores/ui'
import type { Article, EntityArticleGroup } from '@/types'
import AppSelect from './AppSelect.vue'
import ContentColumn from './ContentColumn.vue'
import ArticleListItem from './ArticleListItem.vue'
import ArticleListSkeleton from './ArticleListSkeleton.vue'
import SelectCapsule from './SelectCapsule.vue'

const articlesStore = useArticlesStore()
const uiStore = useUiStore()

/** 实体分组数据（评分已在后端降序） */
const groups = ref<EntityArticleGroup[]>([])
/** 加载状态：覆盖「评分 + 查询」整个聚合过程（评分可能秒级，空态绝不能提前出现） */
const loading = ref(false)
/** 错误信息（加载失败时展示） */
const error = ref<string | null>(null)
/** 评分阈值（与智能摘要保持一致）；回溯天数做成可调（空态引导"调长回溯"就有了着落） */
const THRESHOLD = 20
const days = ref(7)
const dayOptions = [
  { value: 7, label: '近 7 天' },
  { value: 30, label: '近 30 天' },
  { value: 90, label: '近 90 天' },
]

/** 列表滚动容器：滚动位置记忆的落点（缓存命中还原滚动用），
 *  也是选中胶囊的定位基准（position: relative，见样式） */
const listEl = ref<HTMLElement | null>(null)
/** 选中胶囊组件实例：与文章阅读同款的 hover / 选中双胶囊 */
const capsuleRef = ref<InstanceType<typeof SelectCapsule> | null>(null)

/**
 * 把选中胶囊同步到当前选中文章的位置
 *
 * 与 ArticleColumn.syncCapsule 同一条规则：点击滑动、布局变化瞬时落位。
 *
 * @param sliding - true 表示用户主动点击，胶囊滑动过去；false 瞬时落位
 */
function syncCapsule(sliding = false): void {
  const body = listEl.value
  const capsule = capsuleRef.value
  if (!body || !capsule) return
  capsule.sync(body.querySelector<HTMLElement>('.article-item.active'), sliding)
}

/**
 * 选中项跑出可视区时把它滚回来（最小移动，已可见不动）
 *
 * 场景：键盘/外部路径改写 selectedArticle 后条目可能在屏幕外——
 * 与阅读列表的 revealActive 行为一致。
 */
function revealActive(): void {
  const body = listEl.value
  if (!body) return
  body.querySelector<HTMLElement>('.article-item.active')?.scrollIntoView({ block: 'nearest' })
}

/**
 * 指针移动时把 hover 胶囊跟到所在条目上（事件委托，mouseover 可冒泡）
 */
function onListMouseOver(e: MouseEvent): void {
  const body = listEl.value
  const capsule = capsuleRef.value
  if (!body || !capsule) return
  capsule.hover((e.target as HTMLElement | null)?.closest<HTMLElement>('.article-item') ?? null)
}

/**
 * 指针离开列表时隐藏 hover 胶囊（relatedTarget 区分"真离开"与列表内部移动）
 */
function onListMouseOut(e: MouseEvent): void {
  const body = listEl.value
  const capsule = capsuleRef.value
  if (!body || !capsule) return
  const to = e.relatedTarget as Node | null
  if (to && body.contains(to)) return
  capsule.hover(null)
}

/** 被折叠的实体集合（默认全部折叠：列表先呈现实体清单，内容按需展开）。Set 整体替换以触发响应式 */
const collapsedEntities = ref(new Set<string>())

/**
 * 切换某实体的折叠/展开态
 *
 * @param entity - 实体名（分组主键）
 */
function toggleGroup(entity: string): void {
  const next = new Set(collapsedEntities.value)
  if (next.has(entity)) {
    next.delete(entity)
  } else {
    next.add(entity)
  }
  collapsedEntities.value = next
  // 折叠/展开会整体移动下方条目：容器自身高度不变，ResizeObserver 不触发，
  // 必须显式重算胶囊几何。传 keepScroll=true——只重算、不许滚动：
  // 这里若允许 ensureVisible 介入，选中文章在可视区外时整列会被滚走，
  // 用户点开的实体当场跑掉（"原地向下展开"被破坏）。
  void nextTick(() => capsuleRef.value?.reposition(true))
}

/**
 * 加载按实体分组的高分文章
 *
 * # 参数
 * * `rescore` - 是否先重算评分。首载/刷新传 true（走 `recommend_feed` 组合命令，
 *   评分与查询在后端一步完成，两步之间有一致性保证）；取消 skip 的恢复走 false
 *   （`high_score_articles` 纯查询——分数没有变化，重算是浪费）。
 *
 * @returns 无返回值；结果写入 `groups` 与模块缓存，失败写入 `error`
 */
async function loadHighScore(rescore: boolean): Promise<void> {
  loading.value = true
  error.value = null
  try {
    const cmd = rescore ? 'recommend_feed' : 'high_score_articles'
    const raw = await invoke<EntityArticleGroup[]>(cmd, {
      days: days.value,
      threshold: THRESHOLD
    })
    // 折叠态初始化：实体**默认全部折叠**（列表先呈现"有哪些实体、各命中几篇"，
    // 内容按需展开）。已有实体保持用户当前的折叠状态不被刷新重置，只把
    // 新出现的实体折叠进去。
    const seen = new Set(groups.value.map((g) => g.entity))
    const next = new Set(collapsedEntities.value)
    for (const g of raw) {
      if (!seen.has(g.entity)) next.add(g.entity)
    }
    collapsedEntities.value = next
    groups.value = raw
    // 列表整体替换后布局已变：胶囊瞬时落位（带过渡会被看成卡顿）
    void nextTick(() => syncCapsule())
    // 成功才写缓存：失败时保留旧缓存（返回旧数据比返回"必须重新加载"友好）
    recommendCache = {
      days: days.value,
      groups: raw,
      collapsed: [...collapsedEntities.value],
      scrollTop: recommendCache?.scrollTop ?? 0
    }
  } catch (e) {
    console.error('加载高分文章失败:', e)
    error.value = String(e)
    groups.value = []
  } finally {
    loading.value = false
  }
}

/**
 * 完整聚合流程：走后端 `recommend_feed` 组合命令，评分 + 分组查询一步完成
 *
 * @returns 无返回值
 */
async function aggregate(): Promise<void> {
  await loadHighScore(true)
}

/**
 * 在应用内打开一篇推荐文章：正文栏**原地**渲染
 *
 * 走 `articlesStore.selectArticle`——文章阅读同一条选中路径：写全局
 * selectedArticle + 落库已读。ContentColumn 是 store 驱动的，selectedArticle
 * 一变它就渲染——不需要切视图、不需要返回凭据。
 *
 * （此前误用 `loadArticle`：它只取详情不写选中态，导致正文栏永远空着。）
 *
 * @param a - 被点击的文章
 * @returns 无返回值
 */
function openArticle(a: Article): void {
  // 先登记"本次来自用户点击"再调用：selectArticle 的选中态写在 await 之后的
  // 微任务里，下面的 watch 据此决定胶囊用滑动还是瞬时落位
  clickedRecently = true
  void articlesStore.selectArticle(a.id)
}

/**
 * 选中态变化的胶囊同步入口（唯一监听点）
 *
 * 与 ArticleColumn 同构：不在点击回调里同步胶囊（会读到上一次的 active），
 * 只在这里 nextTick 等 active 类落位后再测量。clickedRecently 决定动效而非同步与否。
 */
let clickedRecently = false
watch(
  () => articlesStore.selectedArticle?.id,
  () => {
    const sliding = clickedRecently
    clickedRecently = false
    void nextTick(() => {
      syncCapsule(sliding)
      revealActive()
    })
  },
)

/**
 * 应用 like / skip 偏好并即时重排
 *
 * @param articleId - 目标文章 ID
 * @param pref - 目标偏好：'like' | 'skip'
 * @returns 无返回值；副作用为回写后端偏好、更新本地标记、skip 时从列表移除该条目
 */
async function handlePreference(articleId: number, pref: 'like' | 'skip'): Promise<void> {
  const article = groups.value
    .flatMap((g) => g.articles)
    .find((a) => a.id === articleId)
  if (!article) return
  // 已处于该偏好则视为取消（再次点击切换回 null），否则置为新偏好
  const next = article.user_preference === pref ? null : pref
  try {
    await articlesStore.setPreference(articleId, next)
    article.user_preference = next
    // skip 后从本地分组移除该条目，实现"实时重排"；取消 skip 时数据已不在本地，
    // 需重新拉取才能恢复——这里直接触发整表刷新以保持简单一致。
    if (next === 'skip') {
      removeArticle(articleId)
    } else if (next === null && pref === 'skip') {
      // 取消 skip：纯查询恢复候选（分数未变，不重算评分）
      void loadHighScore(false)
    }
  } catch (e) {
    console.error('设置偏好失败:', e)
  }
}

/**
 * 从本地分组中移除指定文章（skip 时调用）
 *
 * @param id - 文章 ID
 */
function removeArticle(id: number): void {
  for (const g of groups.value) {
    const idx = g.articles.findIndex((a) => a.id === id)
    if (idx !== -1) {
      g.articles.splice(idx, 1)
      break
    }
  }
  // 空分组直接剔除，避免留下无文章的实体标题
  groups.value = groups.value.filter((g) => g.articles.length > 0)
}

/** 整个推荐流是否为空（无分组） */
const isEmpty = (): boolean => !loading.value && groups.value.length === 0

onMounted(() => {
  // 缓存命中（回溯天数一致）：直接恢复列表、折叠状态与滚动位置，不重跑评分与查询。
  // 这是从其它视图返回时的主路径——秒开，且用户回到刚才浏览到的位置。
  if (recommendCache && recommendCache.days === days.value) {
    // 模块块里的 CachedGroup 是结构化的宽类型（articles 为 unknown[]），恢复时
    // 收窄回 EntityArticleGroup[]——同一份数据，只是类型断言，无运行时转换
    groups.value = recommendCache.groups as EntityArticleGroup[]
    collapsedEntities.value = new Set(recommendCache.collapsed)
    nextTick(() => {
      if (listEl.value) listEl.value.scrollTop = recommendCache?.scrollTop ?? 0
      // 恢复的列表里可能已有选中项（离开前读过的那篇），胶囊瞬时落位
      syncCapsule()
    })
    return
  }
  void aggregate()
})

onBeforeUnmount(() => {
  // 记住离开时的折叠状态与滚动位置，下次挂载还原
  if (recommendCache) {
    recommendCache.collapsed = [...collapsedEntities.value]
    if (listEl.value) recommendCache.scrollTop = listEl.value.scrollTop
  }
})

/** 回溯天数变化：纯查询重查（分数与天数无关，不重算评分） */
function onDaysChange(): void {
  if (!loading.value) void loadHighScore(false)
}
</script>

<template>
  <section class="recommend-view">
    <!-- 左列：文章列表栏（与阅读视图同一宽度变量，用户的列宽调节在这里同样生效）。
         列表按关注实体折叠分组；条目复用阅读视图的 ArticleListItem（样式天然一致），
         点条目在右栏原地读全文 -->
    <aside class="rv-list-col">
      <header class="rv-list-head">
        <div class="rv-head-titles">
          <h2 class="rv-title">智能推荐</h2>
          <p class="rv-sub">关注实体 · 评分 ≥ {{ THRESHOLD }}</p>
        </div>
        <div class="rv-head-actions">
          <AppSelect v-model="days" :options="dayOptions" width="auto" title="回溯天数" @update:model-value="onDaysChange" />
          <button class="rv-refresh" :disabled="loading" title="重新聚合（重算评分）" @click="aggregate">
            <svg
              viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"
              stroke-linecap="round" stroke-linejoin="round"
              :class="{ spinning: loading }"
            >
              <path d="M21 12a9 9 0 1 1-2.64-6.36"></path>
              <polyline points="21 3 21 9 15 9"></polyline>
            </svg>
          </button>
        </div>
      </header>

      <!-- 加载失败：占据列表栏。用全局 .state-block（与阅读列表空态同一套状态表达）。
           原先只有一行裸红字"加载失败：xxx"，没有图标、没有重试、没有容器——
           一行错误字符串既不像"出错了"，也没给出下一步，读起来像日志漏到了界面上。 -->
      <div v-if="error" class="rv-state state-block is-error">
        <span class="rv-empty-icon" aria-hidden="true">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="9"></circle>
            <line x1="12" y1="7.5" x2="12" y2="13"></line>
            <circle cx="12" cy="16.5" r="0.9" fill="currentColor" stroke="none"></circle>
          </svg>
        </span>
        <p class="rv-empty-title">推荐暂时加载不出来</p>
        <p class="rv-empty-hint">{{ error }}</p>
        <button class="rv-retry" type="button" @click="aggregate">重试</button>
      </div>

      <!-- 加载态：与阅读列表切源时同一套骨架屏（ArticleListSkeleton），
           行几何即真实条目几何，加载完成切换时列表不跳版。
           评分是秒级慢步骤，骨架行 + 头部旋转的刷新图标共同表达"在算"，
           不再使用遮罩——阅读视图从不遮挡列表，这里也不该有第二种加载语态。 -->
      <div v-else-if="loading" class="rv-loading" aria-hidden="true">
        <ArticleListSkeleton :rows="9" />
      </div>

      <!-- 真空态：给行动，不给判词。两个按钮各自通向"让推荐出现"的直接路径 -->
      <div v-else-if="isEmpty()" class="rv-empty state-block">
        <span class="rv-empty-icon" aria-hidden="true">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 3l1.9 5.8a2 2 0 0 0 1.3 1.3L21 12l-5.8 1.9a2 2 0 0 0-1.3 1.3L12 21l-1.9-5.8a2 2 0 0 0-1.3-1.3L3 12l5.8-1.9a2 2 0 0 0 1.3-1.3z"></path>
          </svg>
        </span>
        <p class="rv-empty-title">近 {{ days }} 天没有命中你关注实体的高分文章</p>
        <p class="rv-empty-hint">推荐以「关注实体」为中心聚合：命中实体的文章评分达标后才会出现在这里</p>
        <div class="rv-empty-actions">
          <button class="btn btn-primary btn-sm" type="button" @click="uiStore.setMainView('research')">
            去研究工作台管理实体
          </button>
          <button
            v-if="days !== 90"
            class="btn btn-secondary btn-sm"
            type="button"
            @click="days = 90; onDaysChange()"
          >
            把回溯放宽到 90 天
          </button>
        </div>
      </div>

      <!-- 折叠分组的文章列表：hover/选中胶囊的宿主（position: relative，
           胶囊必须渲染在条目之前、作为直接子元素——约束见 SelectCapsule 注释） -->
      <div
        v-else
        class="rv-list"
        ref="listEl"
        @mouseover="onListMouseOver"
        @mouseout="onListMouseOut"
      >
        <SelectCapsule ref="capsuleRef" variant="accent" :container="() => listEl" />
        <section v-for="g in groups" :key="g.entity" class="rv-group">
          <!-- 分组头：点击折叠/展开。视觉与阅读列表的 .date-group-header 完全同款：
               小号灰字、与卡片标题同左缩进（26px）、吸顶不透明底、底部一条发丝线。
               仅多一个小倒三角表达折叠态（阅读的日期分组不可折叠，这里是必需的动 affordance） -->
          <button
            class="rv-group-head"
            type="button"
            :aria-expanded="!collapsedEntities.has(g.entity)"
            @click="toggleGroup(g.entity)"
          >
            <svg
              class="rv-caret"
              :class="{ folded: collapsedEntities.has(g.entity) }"
              viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"
              stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            >
              <polyline points="6 9 12 15 18 9"></polyline>
            </svg>
            <span class="rv-entity">{{ g.entity }}</span>
            <span class="rv-count">{{ g.articles.length }}</span>
          </button>

          <template v-if="!collapsedEntities.has(g.entity)">
            <ArticleListItem
              v-for="a in g.articles"
              :key="a.id"
              :article="a"
              :active="articlesStore.selectedArticle?.id === a.id"
              show-pref-actions
              reserve-thumb
              overlay-pref-actions
              @select="openArticle"
              @preference="handlePreference"
            >
              <template #meta-extra>
                <span v-if="a.entity_score" class="rv-score" :class="{ hot: a.entity_score >= 80 }">
                  {{ a.entity_score }}分
                </span>
              </template>
            </ArticleListItem>
          </template>
        </section>
      </div>
    </aside>

    <!-- 右列：正文栏。与文章阅读共用同一个 ContentColumn（全局 store 驱动，
         selectedArticle 变化即渲染；未选中时显示自定义文案的阅读同款空态） -->
    <ContentColumn
      empty-title="从左侧选一篇推荐文章"
      empty-hint="推荐按关注实体分组，展开分组后点任意条目即可在这里阅读全文"
    />

  </section>
</template>

<style scoped>
.recommend-view {
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
  height: 100%;
  overflow: hidden;
}
/* 左列文章列表栏：宽度沿用阅读视图的 --article-w（用户可拖拽调节），回退值与
   ArticleColumn 一致（360px）。面板材质同样对齐阅读：压深一档的 --surface-muted
   导航面 + --shell-hair 发丝线，两栏（阅读↔推荐）切换时深浅不再跳变。 */
.rv-list-col {
  width: var(--article-w, 360px);
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  border-right: 1px solid var(--shell-hair, var(--border, #eee));
  background: var(--surface-muted);
}
.rv-list-head {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--border, #eee);
}
.rv-head-titles {
  min-width: 0;
}
.rv-title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text-primary, #111);
  white-space: nowrap;
}
.rv-sub {
  margin: 2px 0 0;
  font-size: 11px;
  color: var(--text-tertiary, #888);
  white-space: nowrap;
}
.rv-head-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}
/* 刷新：对齐阅读工具条的 .tb-icon 轻量图标按钮（无边框、透明底、hover 出淡底），
   loading 时图标旋转——与阅读刷新同一反馈语言 */
.rv-refresh {
  display: grid;
  place-items: center;
  width: 30px;
  height: 28px;
  border: none;
  border-radius: var(--r-md, 8px);
  background: none;
  color: var(--text-tertiary, #888);
  cursor: pointer;
  transition: background var(--dur, 0.15s) var(--ease, ease), color var(--dur, 0.15s) var(--ease, ease);
}
.rv-refresh svg {
  width: 15px;
  height: 15px;
}
.rv-refresh svg.spinning {
  animation: rv-spin 0.8s linear infinite;
}
.rv-refresh:disabled {
  opacity: 0.5;
  cursor: default;
}
.rv-refresh:hover:not(:disabled) {
  background: var(--fill, #f2f2f2);
  color: var(--text-primary, #111);
}
/* 错误 / 空态：布局职责（撑满剩余高度）留在 scoped，居中 / 配色 / 间距
   全部交给全局 .state-block——与阅读列表空态、订阅栏共用同一套状态表达 */
.rv-state,
.rv-empty {
  flex: 1;
  min-height: 0;
}
.rv-empty-icon {
  display: block;
  width: 30px;
  height: 30px;
  margin-bottom: 8px;
  color: var(--text-tertiary);
}
.rv-empty-icon svg {
  width: 100%;
  height: 100%;
}
.rv-empty-title {
  margin: 0;
  font-size: var(--fs-sm);
  font-weight: 500;
  color: var(--text-secondary);
}
.rv-empty-hint {
  margin: 0;
  font-size: var(--fs-xs);
}
/* 错误态：标题与说明都继承 .state-block.is-error 的语义色。
   两行文案若保留中性灰，"出错了"只剩一个图标在表达，而错误正文本身
   （后端原话）恰恰是用户唯一能拿去搜索 / 反馈的信息，不该比标题更淡。 */
.rv-state.is-error .rv-empty-title,
.rv-state.is-error .rv-empty-hint {
  color: inherit;
}
.rv-state.is-error .rv-empty-hint {
  opacity: 0.85;
  /* 后端错误串可能很长（含 SQL / 路径），必须允许任意位置折行，
     否则会把列表栏撑出横向滚动 */
  overflow-wrap: anywhere;
}
/* 重试：错误态必须自带出口。红色描边的次要按钮——它不是主操作，
   但也不能弱化成文字链接，否则和上面两行说明糊在一起。 */
.rv-retry {
  margin-top: var(--sp-1);
  height: 28px;
  padding: 0 var(--sp-3);
  border: 1px solid currentColor;
  border-radius: var(--r-md);
  background: transparent;
  color: var(--danger-text);
  font-family: inherit;
  font-size: var(--fs-xs);
  cursor: pointer;
  transition: background var(--m-tap) var(--m-ease-out);
}
.rv-retry:hover {
  background: color-mix(in srgb, var(--danger) 10%, transparent);
}
.rv-empty-actions {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 8px;
  margin-top: 12px;
}
/* 加载态骨架容器：ArticleListSkeleton 的行几何已与真实条目一致，
   这里只补容器布局（撑满 + 滚动 + 滚动条配重内边距），与 .rv-list 同规则 */
.rv-loading {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  /* 同 .rv-list：与真实列表同宽，加载完成时不横移 */
  scrollbar-gutter: stable;
  padding-top: 6px;
  padding-left: var(--sb-w, 13px);
}
/* 折叠分组的列表：滚动容器。
   - position: relative 是选中胶囊的定位基准；
   - 左侧 padding-left 用 --sb-w 做与滚动条等宽的"视觉配重"（与阅读
     .article-body 同一条规则）：滚动条只出现在右侧，不补偿的话高亮块看起来偏左；
   - --cap-* 决定胶囊左右留白，与阅读同取 --sp-05。 */
.rv-list {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  /* 同 .feed-list：恒定预留滚动条槽位。展开 / 折叠分组会改变列表总高度，
     分组的文章总数（margin-left:auto 右对齐）不该因此左右跳。 */
  scrollbar-gutter: stable;
  padding: 4px 4px 20px var(--sb-w, 6px);
  --cap-left: 4px;
  --cap-right: 4px;
}
.rv-group {
  margin-bottom: 2px;
}
/* 分组头：结构对齐阅读列表 .date-group-header（吸顶 + 不透明底 + 底部发丝线、
   左缩进 16px 与卡片标题对齐），字号**与卡片标题完全一致**（var(--fs-md) = 15px，
   见 ArticleListItem 的 .feed-item-title）：实体名是这个列表的导航主键，
   比标题小一档就会被读成"辅助标记"。同字号后靠颜色与字重区分层级——
   次级色（text-secondary）+ 600（未读标题是主色 text-primary），
   分组头读作"节标题"，条目仍一眼是内容。
   日期分组头维持 fs-xs 小字不跟改（日期只是辅助标记）。 */
.rv-group-head {
  width: 100%;
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  padding: var(--sp-1) var(--sp-3) var(--sp-1) 16px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: var(--surface-muted);
  position: sticky;
  top: 0;
  z-index: 2;
  cursor: pointer;
  font: inherit;
  font-size: var(--fs-md);
  font-weight: 600;
  line-height: 1.45;
  text-align: left;
  color: var(--text-secondary);
}
/* 悬停只补一层淡底表达"可点"，字号与颜色不动（若变色会让分组头看起来像又一级条目） */
.rv-group-head:hover {
  background: var(--fill-secondary, var(--fill));
}
.rv-caret {
  width: 13px;
  height: 13px;
  flex-shrink: 0;
  color: var(--text-tertiary);
  opacity: 0.8;
  transition: transform var(--dur, 0.15s) var(--ease, ease);
}
.rv-caret.folded {
  transform: rotate(-90deg);
}
.rv-entity {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 条目数：退回小字弱化——层级表达交给实体名的字号与字重，计数只做辅助标注 */
.rv-count {
  flex-shrink: 0;
  font-size: var(--fs-xs);
  font-weight: 400;
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
/* 实体评分：经 ArticleListItem 的 meta-extra 插槽注入，样式在此
   （插槽内容编译在宿主作用域，scoped 属性自然命中）。

   三点约束缺一不可，否则窄栏下 "100分" 会折成 "100" + "分" 两行：
   ① flex: 0 0 auto —— 拒绝参与收缩。这是**排序键**，压窄它等于让排名不可读；
   ② white-space: nowrap —— 数字与"分"之间允许 CJK 断行，只靠 ① 仍可能在
      极窄时被最小内容宽度挤压，nowrap 把断点彻底封死；
   ③ min-width + 右对齐 —— 9分 / 100分 宽度不同，定宽右对齐才能让上方的时间戳
      在整列里保持同一右边缘（否则同一列的时标会随分值长短左右抖）。
   等宽数字字体与时间戳同源（--font-num），评分列读起来才像"数据列"而非散文。 */
.rv-score {
  flex: 0 0 auto;
  white-space: nowrap;
  min-width: 2.5em;
  text-align: right;
  font-family: var(--font-num);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  letter-spacing: -0.01em;
  color: var(--text-tertiary, #999);
}
.rv-score.hot {
  color: var(--tone-amber);
}
/* 刷新按钮 loading 旋转用的 keyframes（scoped keyframes 带作用域后缀，须留在本文件） */
@keyframes rv-spin {
  to { transform: rotate(360deg); }
}
</style>
