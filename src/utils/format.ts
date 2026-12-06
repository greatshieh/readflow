/**
 * 展示层格式化工具
 *
 * # 职责
 * 提供纯函数式的展示格式化能力：相对时间、完整日期时间、千分位整数、两位小数价格、带符号百分比。
 * 主要被列表、正文、状态栏、行情面板与标题栏 ticker 消费。
 *
 * # 设计意图
 * - **纯函数、无副作用**：不依赖 Pinia、不触后端、不读全局状态，
 *   因此可以安全地在模板、computed 中被高频调用。
 * - **本地化写死为 zh-CN**：ReadFlow 面向中文阅读场景，文案与日期格式统一使用
 *   中文习惯（"3 分钟前"、"2024/01/15 14:30"），不随浏览器语言漂移。
 *   千分位例外——数字分组用 en-US 的 `1,284` 写法，与中文语境的阅读习惯一致，
 *   且不受运行环境 locale 影响（`toLocaleString('zh-CN')` 的归组符号随 ICU 版本漂移，
 *   曾出现同一界面里同时存在 `1,284` 与 `1284`）。
 * - **数值格式化只有这一处出口**：涨跌、报价、计数此前在 5 个组件里各写一份，
 *   同一屏上出现过 `+1.2%` / `+1.20%` 两种精度。新增数值展示请复用本文件。
 * - **只做"必要的数据处理"**：这些转换属于展示层必需，
 *   符合"前端只做展示 + 必要数据处理"的架构规则，不涉及任何业务数据获取。
 *
 * # 注意事项
 * - 后端时间统一以 UTC（ISO 8601 字符串）下发，`new Date(dateStr)` 会按运行机器的
 *   本地时区解析，因此展示结果为本地时间，这是预期行为。
 * - `formatDistance` 以 `now - date` 计算差值：若传入未来时间会得到负数，
 *   从而落到"刚刚"分支，属于既有实现的边界行为。
 * - 三个数值格式化函数对非有限数（`NaN` / `Infinity` / `undefined` 强转结果）一律返回 `—`，
 *   不做静默补零：缺数据与真值 0 在金融语境里是两回事。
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
 * 后端时间字符串 → Date
 *
 * SQLite 的 `CURRENT_TIMESTAMP` 产出 `2026-12-06 08:00:00`：空格分隔、**无时区标记**。
 * `new Date()` 会把它按本地时区解析，界面上就会整体偏 8 小时（东八区）。
 * 这里补成 `T` + `Z` 强制按 UTC 读，与后端下发的语义一致。
 *
 * @param raw - 后端时间字符串（可能已是带 `T` 的 ISO 形式）
 * @returns 解析结果；空串或非法时间返回 null（调用方决定显示什么）
 */
export function parseUtc(raw: string): Date | null {
  if (!raw) return null
  const iso = raw.includes('T') ? raw : `${raw.replace(' ', 'T')}Z`
  const date = new Date(iso)
  return Number.isNaN(date.getTime()) ? null : date
}

/**
 * 相对时间（秒级时间戳）→ "刚刚 / N 分钟前 / N 小时前 / N 天前 / 月日"
 *
 * 全应用只有这一处把时间差翻译成中文：文章列表、笔记列表、批注列表原本各写一份，
 * 三处的"几天前"分界点还不一致（一处 7 天、一处 30 天）。
 *
 * @param mtime - Unix 秒级时间戳；0 或负值视为"没有时间"
 * @returns 相对时间文案；超过一周退化为中文短日期，无时间时返回空串
 */
export function formatAgo(mtime: number): string {
  if (!mtime || mtime <= 0) return ''
  const diff = Date.now() / 1000 - mtime
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)} 天前`
  return shortDate(new Date(mtime * 1000))
}

/**
 * 后端时间字符串（UTC）→ 相对时间
 *
 * @param raw - 后端下发的时间串
 * @returns 相对时间文案；解析失败返回空串（列表里宁可留白也不显示 "Invalid Date"）
 */
export function formatAgoUtc(raw: string): string {
  const date = parseUtc(raw)
  return date ? formatAgo(date.getTime() / 1000) : ''
}

/**
 * 后端时间字符串（UTC）→ 中文短日期（如"12 月 6 日"）
 *
 * 用于"这条记录是哪天留下的"这类只关心日期的场景；与 `formatAgoUtc` 分工：
 * 一个回答"多久以前"，一个回答"哪天"。
 *
 * @param raw - 后端下发的时间串
 * @returns 中文短日期；解析失败返回空串
 */
export function formatDateUtc(raw: string): string {
  const date = parseUtc(raw)
  return date ? shortDate(date) : ''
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
  return formatAgo(date.getTime() / 1000) || '—'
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

/**
 * 千分位整数（1284 → 1,284）
 *
 * 用于计数类展示：未读数、今日新增、字数。千分位让四位数以上能一眼数位，
 * `1284` 与 `1,284` 的读速差很远，状态栏与 KPI 卡的刷新感知依赖它。
 *
 * @param n - 原始数值
 * @returns 带千分位的整数字符串；非有限数返回 `—`
 */
export function formatInt(n: number): string {
  if (!Number.isFinite(n)) return '—'
  return n.toLocaleString('en-US')
}

/**
 * 两位小数价格（3094.668 → 3,094.67）
 *
 * # 为什么 0 也返回 `—`
 * 行情接口缺快照时后端给的是 `0` 而不是 `null`（新浪解析失败、节假日未开盘）。
 * 若照常渲染成 `0.00`，界面会声称"这只股票价格是零"——比留白更糟。
 * 真实证券价格不存在 0，因此这里把 0 与缺数据视为同一件事。
 *
 * @param n - 价格 / 指数点位 / 收盘价
 * @returns 千分位 + 两位小数；非有限数或 0 返回 `—`
 */
export function formatPrice(n: number): string {
  if (!Number.isFinite(n) || n === 0) return '—'
  return n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
}

/**
 * 带符号百分比（1.234 → +1.23%）
 *
 * 正数显式补 `+`、负数由 `toFixed` 自带 `-`。两位小数是全应用统一的涨跌精度：
 * 精度混用（`+1.2%` 与 `+1.20%` 并排）会让同一块面板读起来像两个数据源。
 *
 * @param n - 百分比数值（已 ×100，如 1.23 表示 1.23%）
 * @returns 形如 `+1.23%` / `-0.45%`；非有限数返回 `—`
 */
export function formatPct(n: number): string {
  if (!Number.isFinite(n)) return '—'
  return `${n > 0 ? '+' : ''}${n.toFixed(2)}%`
}
