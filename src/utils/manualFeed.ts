/**
 * 手动收录源（模块 5）的前端侧约定
 *
 * # 为什么需要在前端认这个源
 * 手动收录的文章和 RSS 文章共用 `articles` 表，归属一个 `manual://inbox` 的伪源。
 * 这个伪源**不是订阅**：它不可抓取、不该出现在侧边栏的订阅树里、也不该被
 * "刷新全部"计数成一条失败的源。后端已按 scheme 跳过抓取（`Feed::is_fetchable`），
 * 但"要不要显示"是展示层的事，只能在这里过滤。
 *
 * # 为什么按 URL 判而不是按名字
 * 名字是给人看的（「手动收录」），用户可以给别的源也起这个名字；URL 有表级
 * UNIQUE 约束，是唯一可靠的判定依据。两边（Rust / TS）用同一串常量，改一处即可。
 */
export const MANUAL_FEED_URL = 'manual://inbox'

/** 手动收录源的显示名（仅用于缺图标时的兜底展示与提示文案） */
export const MANUAL_FEED_NAME = '手动收录'

/**
 * 这个源是否手动收录伪源
 *
 * @param url - 订阅源地址（`Feed.url`）
 * @returns 是手动收录源时返回 `true`
 */
export function isManualFeedUrl(url: string | undefined | null): boolean {
  return (url || '').trim().toLowerCase() === MANUAL_FEED_URL
}
