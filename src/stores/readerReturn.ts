/**
 * 阅读区返回凭据 Store（Pinia）
 *
 * # 职责
 * 记住"这次进阅读区是从首页的哪一条要闻跳进来的"，并负责把用户送回去：
 * - `current`：阅读区工具条上那条「← 今日要闻 3 / 10」的**唯一**显隐依据；
 * - `back()`：一次返回的唯一入口（工具条入口 / `Alt+←` / `⌘[` 共用）；
 * - `pending`：交给首页的凭据——"这次落回首页要把速览弹窗开到这一条"。
 *
 * # 为什么需要它
 * 首页点开要闻 → 速览弹窗 → 「在阅读区打开」是一次**跨界跳转**：弹窗与它的
 * 下标（第几条 / 共几条）、列表滚动位置全都是 `TodayView` 的局部状态，
 * 而 `setMainView('articles')` 会把 TodayView 整个卸载。用户读完回到首页，
 * 看到的是一个重新拉过数据的空白首屏——不是"回去"，是"重来"。
 * 所以跳转前把落点记在这里（store 不随视图卸载），回来时按它复原。
 *
 * # 为什么按 articleId 而不是下标
 * 首页要闻是"当天实时"的数据：跳走期间同步任务可能插入新文章、清理任务可能删掉旧的。
 * 下标 3 回来时可能已经指向另一篇。凭据只认 articleId，回到首页后按它重新找下标；
 * 找不到（被清理 / 被顶出前十条）就老实停在首页，不硬开一个错位的弹窗。
 *
 * # 为什么是单条快照，不是栈
 * 与 `originTrail` 同一个理由：用户想回的是**刚才那一条要闻**，不是走一遍浏览器历史。
 * 再跳一次（从另一条要闻进阅读区）时旧落点已经不可能被"上一步"抵达，push 即覆盖。
 *
 * # 为什么清除要等送达
 * 清除点有三处，且都不在 `back()` 里：
 * 1. 送达：`TodayView` 消费凭据后清（"送达即回收"）；
 * 2. 换了篇：用户在阅读区自己选了别的文章，这条 trail 就不再描述他手上这一篇；
 * 3. 新的跳转：push 覆盖。
 * 在 `back()` 里清就是把"先清再试"重演一遍——目标一旦打不开，用户既没有回到首页、
 * 也没有入口可点（这是 `originTrail` 与 `reportPeriod` 都踩过的坑）。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref, watch } from 'vue'
import { useArticlesStore } from '@/stores/articles'
import { useUiStore } from '@/stores/ui'

/** 一条跳转落点 */
export interface ReaderReturnRecord {
  /** 跳出去的那篇文章：回到首页时按它找"第几条"，也是判断这条 trail 是否还成立的主键 */
  articleId: number
  /** 跳出去时在要闻列表里的下标（0 起，用于文案 `3 / 10` 与兜底定位） */
  index: number
  /** 跳出去时要闻列表的总条数（只用于文案，不参与匹配） */
  total: number
}

/** 待消费的落点：首页拿到它就把速览弹窗开到这一条 */
export interface ReaderReturnPending {
  articleId: number
}

export const useReaderReturnStore = defineStore('readerReturn', () => {
  const uiStore = useUiStore()
  const articlesStore = useArticlesStore()

  /** 当前落点（null = 阅读区工具条不显示返回入口） */
  const current = ref<ReaderReturnRecord | null>(null)

  /** 待消费的落点（`back()` 写入，`TodayView` 首屏加载完后取走） */
  const pending = ref<ReaderReturnPending | null>(null)

  /**
   * 记下一次跳转
   *
   * 调用时机有讲究：必须在 `selectArticle(id)` **完成之后**。提前记的话，
   * 阅读区挂载时手上还是上一篇（甚至是空态），下面那条 "换了篇就作废" 的 watch
   * 会立刻把刚落下的凭据清掉——表现是"点了跳转，返回入口一闪就没"。
   *
   * @param record - 落点（articleId 必填，index / total 只用于文案）
   */
  function push(record: ReaderReturnRecord): void {
    current.value = record
    pending.value = null
  }

  /**
   * 清掉落点（工具条入口随之消失）
   *
   * 只清 `current`，不动 `pending`：`pending` 表达的是"一次正在路上的返回"，
   * 它的生命周期到被首页取走为止，与本条 trail 是否还显示无关。
   */
  function clear(): void {
    current.value = null
  }

  /**
   * 回到今日要闻
   *
   * 只做两件事：写下落点凭据、切到首页。**不清 `current`**——清除落在送达方
   * （`TodayView` 消费凭据时），理由见文件头"为什么清除要等送达"。
   *
   * 顺序不能换：先写 `pending` 再切视图，因为 `setMainView` 会同步卸载阅读区、
   * 挂载首页，而首页的首屏加载是异步的——它读 `pending` 时凭据必须已经在。
   *
   * @returns 无返回值；没有落点时静默（按钮本身也不渲染）
   */
  function back(): void {
    const record = current.value
    if (!record) return
    pending.value = { articleId: record.articleId }
    uiStore.setMainView('today')
  }

  /**
   * 取走落点（取走即清空，避免首页重复开弹窗）
   *
   * 同时清掉 `current`：凭据被取走意味着这次返回已经送达，
   * 留着那条 trail 会让用户下次回到阅读区时看到一个指向"上一轮"的返回入口。
   *
   * @returns 落点；没有在途返回时为 null
   */
  function consumePending(): ReaderReturnPending | null {
    const p = pending.value
    pending.value = null
    current.value = null
    return p
  }

  /**
   * 换了篇就作废
   *
   * 用户跳过之后在阅读区自己点了别的文章（列表 / `n` `p` / 命令面板 / 报告引用），
   * 这条 trail 描述的就不再是他手上这一篇了。留着它有两个坏处：
   * 文案里的「3 / 10」在说另一篇的位置；而"回到今日要闻"此时已不是他的来路。
   *
   * 不处理 `undefined`（回到空态）之外的特殊情况：文章被清理时 `selectedArticle`
   * 变 null，同样清掉——那时也没有"这一篇"可言了。
   */
  watch(
    () => articlesStore.selectedArticle?.id,
    (id) => {
      const record = current.value
      if (!record) return
      if (id !== record.articleId) clear()
    },
  )

  return { current, pending, push, clear, back, consumePending }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，界面表现是「点了没反应」。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useReaderReturnStore, import.meta.hot))
}
