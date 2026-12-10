/**
 * 「打开某条判断」的待决意图通道
 *
 * # 为什么需要它
 * 命令面板检索到判断或证据时，点进去要落到「研究工作台 → 论点 → 那一条」。
 * 但面板与工作台是两个互不相识的组件：面板只认得 `open-research` 这个窗口事件，
 * 而"当前在哪个页签"是工作台的本地状态，面板既拿不到、也不该拿。
 *
 * # 为什么不"先打开工作台、再补一次切页签"
 * 事件是同步派发，工作台要等下一次 flush 才挂载——面板那一刻已经返回，没有"之后再补"的时机。
 * 即便补上，也会和工作台自己的落点逻辑抢同一个变量（带报告意图时它是
 * `tab = 'reports'`，见 `ResearchWorkbench` 的 setup），谁后跑谁赢——
 * 表现就是"点了论点，出来的是报告"。
 *
 * 所以走「先记账、再由工作台消费」：面板只写下 ID，工作台在自己
 * **确定要变为可见**的那一刻来取。这与 `reportPeriod.consumePendingOpen()`
 * 是同一个模式（同一条教训：意图必须由接收方在确定能消费的时刻取走）。
 *
 * # 为什么是模块级变量而不是 Pinia
 * 它只表达"这一次进入的落点"，没有跨组件观察者、不驱动任何渲染。
 * 放进 store 会让人以为可以 `watch` 它，而它本来就是一次性的。
 *
 * # `thesisId` 为 null 的含义
 * "只切到论点页签，不打开具体某条"。命令面板里一条还没挂到任何论点的高亮
 * 就是这种情况——把它拦下来不给点，比"点了落到论点列表"更糟：
 * 用户要找的就是那段原文，至少让他看到自己在找什么。
 *
 * # 滞留风险
 * 只在 `ResearchWorkbench` 的 setup 里消费，且消费即清空。
 * 若工作台最终没被打开（例如外层拦住了），这个值会留到下一次进入——
 * 那一次的落点就会变成上次点的那条判断。这是刻意的取舍：
 * 反过来的代价（提前清空）是"点了没反应"，更难解释。
 */

/** 论点页签内的分段：判断台账 / 待跟踪备忘录 */
export type ThesisSegment = 'theses' | 'watch'

/** 待决意图：`thesisId` 为 null 表示只切页签 */
export interface PendingThesisOpen {
  thesisId: number | null
  /**
   * 落到哪个分段；缺省 `theses`（判断台账）
   *
   * 备忘录到期从首页待办跳过来时要落在「待跟」而不是「判断」——
   * 落错分段的代价是用户看到一张没有那条备忘的表，以为功能坏了。
   */
  segment?: ThesisSegment
  /**
   * 落地后是否直接展开「记一条」表单
   *
   * 命令面板的「记一条待跟」用它：记是冲动，入口必须在一步之内。
   * 落在列表上还要用户自己再点一次「+ 记一条」，那股劲通常就没了。
   */
  openAdd?: boolean
}

/** 当前待决意图（null = 没有） */
let pending: PendingThesisOpen | null = null

/**
 * 意图变更时广播的窗口事件名
 *
 * # 为什么需要它
 * 「先记账、接收方消费」只覆盖了**工作台还没挂载**的情况。如果工作台此刻就开着
 * （用户正在研究工作台里按了 Ctrl/⌘K），`open-research` 不会让它重新挂载，
 * setup 不会重跑，意图就一直躺着——用户看到的是"点了没反应"。
 * 广播一个事件让已挂载的工作台就地消费，两条路径共用同一个 `consume`，
 * 谁先取到谁清空，不会重复生效。
 */
export const THESIS_JUMP_EVENT = 'thesis-jump'

/**
 * 记下"接下来打开工作台时要落到这条判断"
 *
 * @param thesisId - 论点 ID；传 null 表示只切到论点页签
 * @param segment - 落到哪个分段；缺省为判断台账
 * @param openAdd - 落地后是否直接展开「记一条」表单（仅「待跟」分段有意义）
 */
export function requestThesisOpen(
  thesisId: number | null,
  segment: ThesisSegment = 'theses',
  openAdd = false,
) {
  pending = { thesisId, segment, openAdd }
  // 同步广播：已挂载的工作台就地消费；未挂载时无人监听，意图留给 setup
  window.dispatchEvent(new CustomEvent(THESIS_JUMP_EVENT))
}

/**
 * 取走待决意图（取走即清空）
 *
 * @returns 待决意图；没有时返回 null
 */
export function consumeThesisOpen(): PendingThesisOpen | null {
  const current = pending
  pending = null
  return current
}
