/**
 * 链接渲染：普通外链 + 应用内引用 chip
 *
 * # 两种 `readflow://` 处理方式不同
 * `readflow://article/12` 是应用内的引用标记，**不能**写成 `<a href>`：
 * 这个 scheme 没有注册协议处理器，WebView 点了毫无反应，还可能被当外链拦截。
 * 这里把它降成 `data-rf-ref` 的 chip，跳转交给宿主的事件委托。
 *
 * # 非法协议为什么降级成 `<span>` 而不是原文
 * 旧渲染器对非法 URL 的处理是"保持 Markdown 原文"，但那要求把已经解析过的
 * token 再吐回源码——换库后做不到，也没必要：链接文字本身是有意义的内容，
 * 保留文字、丢掉危险的 href 是更稳的降级。
 */

import type MarkdownIt from 'markdown-it'
import type { RendererRule } from 'markdown-it'
import { escapeHtml, sanitizeUrl } from './escape'

/** 应用内引用协议前缀 */
const RF_SCHEME = 'readflow://'

/**
 * 开标签渲染
 *
 * 用栈记录对应的闭标签：`link_close` 拿不到 `link_open` 的 token，
 * 而「降级成 span」需要闭合时输出 `</span>`。渲染是同步顺序的，一个栈足够。
 */
export function installLinkRules(md: MarkdownIt): void {
  const closeStack: string[] = []

  const linkOpen: RendererRule = (tokens, idx) => {
    const token = tokens[idx]
    const href = token.attrGet('href') ?? ''
    const title = token.attrGet('title')

    if (href.startsWith(RF_SCHEME)) {
      closeStack.push('</a>')
      const t = escapeHtml(href)
      const tip = escapeHtml(title || '引用的原文')
      return `<a class="md-rf-ref" data-rf-ref="${t}" title="${tip}">`
    }

    const safe = sanitizeUrl(href)
    if (!safe) {
      closeStack.push('</span>')
      return '<span>'
    }
    closeStack.push('</a>')
    const tip = title ? ` title="${escapeHtml(title)}"` : ''
    return `<a href="${escapeHtml(safe)}" target="_blank" rel="noopener noreferrer"${tip}>`
  }

  const linkClose: RendererRule = () => closeStack.pop() ?? '</a>'

  md.renderer.rules.link_open = linkOpen
  md.renderer.rules.link_close = linkClose
}
