/**
 * 双链 `[[标题]]` / `[[标题|别名]]`
 *
 * # 为什么是 inline rule 而不是后处理
 * 后处理要在已经生成的 HTML 上做字符串替换，标签内的 `[[` 会被误伤（代码块里
 * 就常有）。inline rule 在分词阶段介入，代码块 / 行内代码里的方括号根本不会走到
 * 这条规则上。
 *
 * # 输出契约
 * `<a class="md-wikilink" data-wikilink="标题" title="链到：标题">显示文字</a>`，
 * **不带 href**：笔记标题不是 URL，写 href 只会让 WebView 当成导航请求。
 * 点击由宿主的事件委托处理（`NoteEditor.vue::onPreviewClick`）。
 */

import type MarkdownIt from 'markdown-it'
import type { RendererRule, StateInline } from 'markdown-it'
import { escapeHtml } from './escape'

/** `[` 的字符码，避免在热路径里反复构造字符串 */
const OPEN = 0x5b

/**
 * 匹配 `[[...]]`
 *
 * 内部不允许换行、不允许再出现 `[`：`[[a]] [[b]]` 这种并排写法如果贪婪匹配，
 * 会从第一个 `[[` 一路吃到最后一个 `]]`。
 */
function wikilinkRule(state: StateInline, silent: boolean): boolean {
  const src = state.src
  const start = state.pos
  if (src.charCodeAt(start) !== OPEN || src.charCodeAt(start + 1) !== OPEN) return false
  const end = src.indexOf(']]', start + 2)
  if (end < 0) return false
  const inner = src.slice(start + 2, end)
  if (!inner || inner.includes('\n') || inner.includes('[')) return false

  // `|` 之后是显示文字：链接身份永远是标题，与 Obsidian 一致
  const bar = inner.indexOf('|')
  const target = (bar < 0 ? inner : inner.slice(0, bar)).trim()
  const label = (bar < 0 ? inner : inner.slice(bar + 1)).trim() || target
  if (!target) return false

  if (!silent) {
    const token = state.push('wikilink', '', 0)
    token.meta = { target, label }
  }
  state.pos = end + 2
  return true
}

/** 把 token 渲染成 chip */
const wikilinkRender: RendererRule = (tokens, idx) => {
  const { target, label } = tokens[idx].meta as { target: string; label: string }
  const t = escapeHtml(target)
  return `<a class="md-wikilink" data-wikilink="${t}" title="链到：${t}">${escapeHtml(label)}</a>`
}

/**
 * 注册双链规则
 *
 * 必须排在 `link` 之前：`[[x]]` 的第一个 `[` 也会被 `link` 规则看到，虽然它最终
 * 会失败，但排在前面的规则先命中就不必走一遍失败路径。
 *
 * @param md - markdown-it 实例
 */
export function wikilinkPlugin(md: MarkdownIt): void {
  md.inline.ruler.before('link', 'readflow_wikilink', wikilinkRule)
  md.renderer.rules.wikilink = wikilinkRender
}
