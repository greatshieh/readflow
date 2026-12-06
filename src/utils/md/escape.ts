/**
 * 渲染层共用的转义与 URL 白名单
 *
 * # 为什么单独一个文件
 * `classContract` / `image` / `wikilink` 三处都要转义属性值，各写一份必然走形。
 * 转义规则与旧版 `utils/markdown.ts` 逐字一致——它决定了输出能否直接 `v-html`。
 */

/**
 * HTML 转义
 *
 * @param s - 原始文本
 * @returns 转义后的文本（& < > " ' 均被替换）
 */
export function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/**
 * 链接协议白名单校验
 *
 * 只放行 `http(s)` 与 `mailto`。`javascript:` / `file:` / `data:` 一律拒绝——
 * 前两者是脚本与本地文件的入口，`data:` 的 `text/html` 在部分 WebView 里仍会执行。
 *
 * @param url - 原始 URL 字符串
 * @returns 安全则返回原串，否则返回 null（调用方降级为纯文本）
 */
export function sanitizeUrl(url: string): string | null {
  const u = url.trim()
  return /^(https?:|mailto:)/i.test(u) ? u : null
}
