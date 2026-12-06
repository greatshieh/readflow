/**
 * 类名契约：把 markdown-it 的输出对齐到既有 CSS
 *
 * # 为什么逐 token 覆写而不是改 CSS
 * `styles/report-content.css` 有 328 行是按旧渲染器的产出写的，`.md-p` / `.md-ul` /
 * `.md-table-wrap` / `.md-pre` / `.md-li-children` 这些类名是**契约**。换渲染库时
 * 改 CSS 会让"报告页、笔记预览、导出 HTML、AI 回答"四处同时漂移；覆写渲染规则
 * 只动一个文件，产出与旧版逐像素一致。
 *
 * # 覆写清单
 * 标题 / 段落 / 列表（含嵌套包裹层）/ 引用块 / 围栏代码 / 表格。
 * 链接在 `readflowRef.ts`、图片在 `image.ts`、callout 在 `callout.ts`，
 * 各自负责一类语法，这里只管"结构性标签 + 类名"。
 */

import type MarkdownIt from 'markdown-it'
import type { RendererRule } from 'markdown-it'
import { escapeHtml } from './escape'
import type { FlatMeta } from './flatten'

/**
 * 拍平段落的闭合时机：下一个 token 若是"容器收尾"，就不再补 `<br>`
 *
 * 不这么做的话，列表项 / 引用块的最后一段后面会多出一个 `<br>`，
 * 把下边框和下一行的间距顶开一截。
 */
const NO_BREAK_BEFORE = new Set([
  'blockquote_close',
  'list_item_close',
  'bullet_list_close',
  'ordered_list_close',
  'bullet_list_open',
  'ordered_list_open',
  'callout_close',
])

/**
 * 注册类名契约
 *
 * @param md - markdown-it 实例
 */
export function installClassContract(md: MarkdownIt): void {
  const rules = md.renderer.rules
  /** 列表嵌套深度：>1 时给内层补 `.md-li-children` 包裹 */
  let listDepth = 0

  rules.heading_open = (tokens, idx) => {
    const level = tokens[idx].tag.slice(1)
    return `<h${level} class="md-h md-h${level}">`
  }

  rules.paragraph_open = (tokens, idx) => {
    const token = tokens[idx]
    // 引用块 / 列表项内的段落不包 `<p>`：`.rc p` 的 0.5em 外边距会把容器撑散
    if ((token.meta as FlatMeta | null)?.flat) return ''
    const cls = token.attrGet('class') || 'md-p'
    return `<p class="${escapeHtml(cls)}">`
  }

  rules.paragraph_close = (tokens, idx) => {
    if (!(tokens[idx].meta as FlatMeta | null)?.flat) return '</p>'
    // 段与段之间补 `<br>`；后面紧跟容器收尾时不补
    let j = idx + 1
    while (j < tokens.length && tokens[j].hidden) j++
    const next = tokens[j]
    return next && NO_BREAK_BEFORE.has(next.type) ? '' : '<br>'
  }

  rules.blockquote_open = () => '<blockquote class="md-quote">'
  rules.blockquote_close = () => '</blockquote>'

  // `~~删除线~~` 默认输出 `<s>`，CSS 写的是 `.rc del`
  rules.s_open = () => '<del>'
  rules.s_close = () => '</del>'

  rules.bullet_list_open = () => {
    listDepth++
    return listDepth > 1 ? '<div class="md-li-children"><ul class="md-ul">' : '<ul class="md-ul">'
  }
  rules.bullet_list_close = () => {
    const nested = listDepth > 1
    listDepth--
    return nested ? '</ul></div>' : '</ul>'
  }

  rules.ordered_list_open = () => {
    listDepth++
    return listDepth > 1 ? '<div class="md-li-children"><ol class="md-ol">' : '<ol class="md-ol">'
  }
  rules.ordered_list_close = () => {
    const nested = listDepth > 1
    listDepth--
    return nested ? '</ol></div>' : '</ol>'
  }

  rules.list_item_open = (tokens, idx) => {
    const extra = tokens[idx].attrGet('class')
    return `<li class="md-li${extra ? ` ${escapeHtml(extra)}` : ''}">`
  }

  const fence: RendererRule = (tokens, idx) => {
    const token = tokens[idx]
    const lang = token.info.trim().split(/\s+/)[0] ?? ''
    const langAttr = lang ? ` data-lang="${escapeHtml(lang)}"` : ''
    return `<pre class="md-pre"><code${langAttr}>${escapeHtml(token.content.replace(/\n$/, ''))}</code></pre>\n`
  }
  rules.fence = fence

  // 四空格缩进的代码块：旧渲染器把它当段落，CommonMark 当代码块。
  // 跟随标准（Obsidian 同样如此），但类名保持一致，样式不用改。
  rules.code_block = (tokens, idx) =>
    `<pre class="md-pre"><code>${escapeHtml(tokens[idx].content.replace(/\n$/, ''))}</code></pre>\n`

  rules.table_open = () => '<div class="md-table-wrap"><table class="md-table">'
  rules.table_close = () => '</table></div>'
}
