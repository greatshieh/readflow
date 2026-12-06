/**
 * Obsidian callout：`> [!type] 标题` + 正文
 *
 * # 为什么在 core 阶段改 token，而不是在渲染阶段改字符串
 * callout 的识别依赖「引用块的第一段以 `[!type]` 开头」——这是 token 层面的结构信息。
 * 在渲染阶段做，就得从已生成的 HTML 里往回抠 `<p>`；在 core 阶段做，只是把
 * `blockquote_open/close` 改成 `callout_open/close` 并剥掉首行，后续的行内解析
 * 自然作用在真正的正文上。
 *
 * # 为什么注册在 `block` 之后、`inline` 之前
 * 必须早于 `inline`：要改的是 `inline.content`（尚未分词成 children 的原始文本），
 * 晚一步改就只改到 content 而 children 还是旧的，渲染出来仍然是 `[!danger] 重点`。
 */

import type MarkdownIt from 'markdown-it'
import type { RendererRule, StateCore, Token } from 'markdown-it'
import { escapeHtml } from './escape'

/** callout 类型 → 中文徽标文案 */
const CALLOUT_LABELS: Record<string, string> = {
  summary: '摘要',
  info: '提示',
  // danger / warning / note 三档给"周期报告的要点三级"用：
  // 高→红、中→黄、低→蓝（见 `styles/report-content.css` 与设计文档 §4.2.4）。
  // 三个语义名借 Obsidian 的既有类型而不是自定义 `[!point-high]`——
  // 自定义类型在 Obsidian 里会退化成裸标签，导出到别处就丢了语义。
  note: '留意',
  tip: '建议',
  quote: '引用',
  warning: '关注',
  danger: '重点',
  success: '完成',
  question: '疑问',
  bug: '缺陷',
  example: '示例',
  abstract: '概览',
  todo: '待办',
}

/** callout_open 上挂的元信息 */
interface CalloutMeta {
  type: string
  title: string
}

/** 首行 `[!type] 标题` */
const HEAD_RE = /^\[!([\w-]+)\]\s*(.*)$/

/**
 * 找出与 `start` 处的 `blockquote_open` 配对的 `blockquote_close` 下标
 *
 * @param tokens - 全部 token
 * @param start - 起始下标
 * @returns 配对的下标；找不到返回 -1
 */
function matchClose(tokens: Token[], start: number): number {
  let depth = 0
  for (let i = start; i < tokens.length; i++) {
    if (tokens[i].type === 'blockquote_open') depth++
    else if (tokens[i].type === 'blockquote_close') {
      depth--
      if (depth === 0) return i
    }
  }
  return -1
}

/**
 * 把引用块改写成 callout 容器
 *
 * @param state - core 规则状态
 */
function calloutCore(state: StateCore): void {
  const tokens = state.tokens
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i].type !== 'blockquote_open') continue
    const close = matchClose(tokens, i)
    if (close < 0) continue

    const pOpen = tokens[i + 1]
    const inline = tokens[i + 2]
    const pClose = tokens[i + 3]
    if (pOpen?.type !== 'paragraph_open' || inline?.type !== 'inline' || pClose?.type !== 'paragraph_close') {
      continue
    }

    const lines = inline.content.split('\n')
    const m = HEAD_RE.exec((lines[0] ?? '').trim())
    if (!m) continue

    const type = m[1].toLowerCase()
    const title = m[2].trim()
    const rest = lines.slice(1).join('\n')

    tokens[i].type = 'callout_open'
    tokens[i].tag = 'div'
    tokens[i].meta = { type, title } satisfies CalloutMeta
    tokens[close].type = 'callout_close'
    tokens[close].tag = 'div'

    if (rest.trim() === '') {
      // 只有标题行：整段隐掉，正文由 callout_open 的标题承担
      pOpen.hidden = true
      inline.hidden = true
      pClose.hidden = true
    } else {
      inline.content = rest
      pOpen.attrSet('class', 'md-callout-p')
    }

    // 其余段落统一用 callout 的段落样式（blockquote 的直接子级）
    const level = pOpen.level
    for (let k = i + 4; k < close; k++) {
      if (tokens[k].type === 'paragraph_open' && tokens[k].level === level) {
        tokens[k].attrSet('class', 'md-callout-p')
      }
    }
  }
}

/**
 * 注册 callout
 *
 * @param md - markdown-it 实例
 */
export function calloutPlugin(md: MarkdownIt): void {
  md.core.ruler.after('block', 'readflow_callout', calloutCore)

  const open: RendererRule = (tokens, idx) => {
    const { type, title } = tokens[idx].meta as CalloutMeta
    const safeType = escapeHtml(type)
    const label = CALLOUT_LABELS[type] ?? safeType
    // 标题与徽标文案相同时不重复渲染：周期报告的要点写成 `> [!danger] 重点`，
    // 徽标已经说了"重点"，再来一行标题会变成"重点 重点"。
    // 保留标题本身是有价值的——导出的 md 在 Obsidian 里要靠它显示级别名。
    const showTitle = title !== '' && title !== label
    const titleHtml = showTitle
      ? `<p class="md-callout-title">${md.renderInline(title)}</p>`
      : ''
    return (
      `<div class="md-callout md-callout-${safeType}">` +
      `<div class="md-callout-head"><span class="md-callout-badge md-callout-badge-${safeType}">${label}</span></div>` +
      titleHtml
    )
  }

  md.renderer.rules.callout_open = open
  md.renderer.rules.callout_close = () => '</div>'
}
