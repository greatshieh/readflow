/**
 * 展示层格式化工具
 *
 * # 职责
 * 提供纯函数式的展示格式化能力：相对时间、完整日期时间。
 * 对外导出 `formatDistance` / `formatFullDate`，
 * 主要被 `components/ArticleColumn.vue`（文章列表）与 `components/ContentColumn.vue`（正文）等界面消费。
 *
 * # 设计意图
 * - **纯函数、无副作用**：不依赖 Pinia、不触后端、不读全局状态，
 *   因此可以安全地在模板、computed 中被高频调用。
 * - **本地化写死为 zh-CN**：ReadFlow 面向中文阅读场景，文案与日期格式统一使用
 *   中文习惯（"3 分钟前"、"2024/01/15 14:30"），不随浏览器语言漂移。
 * - **只做"必要的数据处理"**：这些转换属于展示层必需，
 *   符合"前端只做展示 + 必要数据处理"的架构规则，不涉及任何业务数据获取。
 *
 * # 注意事项
 * - 后端时间统一以 UTC（ISO 8601 字符串）下发，`new Date(dateStr)` 会按运行机器的
 *   本地时区解析，因此展示结果为本地时间，这是预期行为。
 * - `formatDistance` 以 `now - date` 计算差值：若传入未来时间会得到负数，
 *   从而落到"刚刚"分支，属于既有实现的边界行为。
 */

/**
 * 中文短日期（月日；跨年时补年份）
 *
 * 全应用只有这一处产出"日期"，列表的绝对日期与正文的完整时间共用它，
 * 否则同一篇文章在列表里是「2024/1/15」、在正文里是「2024/01/15 14:30」，
 * 两种写法并存会让界面读起来像两个产品拼起来的。
 *
 * @param date - 已解析的 Date
 * @returns 形如 `12 月 1 日`；非本年时形如 `2025 年 12 月 1 日`
 */
function shortDate(date: Date): string {
  const md = `${date.getMonth() + 1} 月 ${date.getDate()} 日`
  const thisYear = new Date().getFullYear()
  return date.getFullYear() === thisYear ? md : `${date.getFullYear()} 年 ${md}`
}

/**
 * 将时间格式化为相对时间描述（如"3 分钟前"）
 *
 * 采用"相对时间 + 超过一周退化为绝对日期"的分级策略：阅读器场景中用户最关心
 * "最近有没有更新"，相对时间比完整日期更易扫读；但超过一周后精确到天反而冗余，
 * 故直接退回中文短日期（与正文 meta 同一种写法，见 `shortDate`）。
 *
 * @param dateStr - ISO 8601 时间字符串（来自后端，UTC）
 * @returns 相对时间文案；超过 7 天返回中文短日期。
 *          传入非法时间时返回 `—`，不再输出 "Invalid Date"
 */
export function formatDistance(dateStr: string): string {
  const date = new Date(dateStr)
  if (Number.isNaN(date.getTime())) return '—'
  const now = new Date()
  const diff = now.getTime() - date.getTime()
  const minutes = Math.floor(diff / (1000 * 60))
  const hours = Math.floor(diff / (1000 * 60 * 60))
  const days = Math.floor(diff / (1000 * 60 * 60 * 24))

  if (minutes < 1) return '刚刚'
  if (minutes < 60) return `${minutes} 分钟前`
  if (hours < 24) return `${hours} 小时前`
  if (days < 7) return `${days} 天前`
  return shortDate(date)
}

/**
 * 将时间格式化为完整的本地日期时间（如"12 月 1 日 08:59"）
 *
 * 用于文章详情页等需要精确时间的场景；与 `formatDistance` 互补：
 * 列表用相对时间扫读，详情用完整时间溯源。
 *
 * # 为什么不用 toLocaleString('zh-CN')
 * 它产出 `2024/01/15 14:30`——斜杠加补零是工程格式，与今日页的
 * 「12 月 1 日 · 星期二」并置时明显是两套写法。这里手写拼接，逐段可控。
 *
 * @param dateStr - ISO 8601 时间字符串（来自后端，UTC）
 * @returns 形如 `12 月 1 日 08:59`（非本年补 `2025 年 `）；非法时间返回 `—`
 */
export function formatFullDate(dateStr: string): string {
  const date = new Date(dateStr)
  if (Number.isNaN(date.getTime())) return '—'
  const hh = String(date.getHours()).padStart(2, '0')
  const mm = String(date.getMinutes()).padStart(2, '0')
  return `${shortDate(date)} ${hh}:${mm}`
}
