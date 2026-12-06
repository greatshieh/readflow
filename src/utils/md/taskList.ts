/**
 * 任务列表：`- [ ] 待办` / `- [x] 已办`
 *
 * # 为什么不用 `<input type="checkbox">`
 * 预览是**只读**的。画一个能点的 checkbox，用户点了会以为改了文件——实际什么
 * 都没发生。这里用 `<span class="md-check">`，靠 CSS 画方框，语义上仍由 `is-done`
 * 表达完成状态。
 *
 * # 为什么挂到 `<li>` 上而不是新建一种列表
 * 任务项在结构上就是普通列表项，缩进、嵌套、混排规则全部相同。只在 li 上加
 * `md-li-task`，其余交给既有的列表样式。
 */

import type MarkdownIt from 'markdown-it'

/** 行首的 `[ ]` / `[x]` */
const TASK_RE = /^\[([ xX])\]\s+/

/**
 * 注册任务列表
 *
 * @param md - markdown-it 实例
 */
export function taskListPlugin(md: MarkdownIt): void {
  // 必须晚于 `inline`：要改的是已经分词好的 children
  md.core.ruler.after('inline', 'readflow_tasklist', (state) => {
    const tokens = state.tokens
    for (let i = 0; i < tokens.length; i++) {
      const inline = tokens[i]
      if (inline.type !== 'inline' || !inline.children) continue
      // 只认列表项的第一段：正文中间出现的 `[ ]` 不是待办
      if (tokens[i - 1]?.type !== 'paragraph_open') continue
      if (tokens[i - 2]?.type !== 'list_item_open') continue

      const first = inline.children[0]
      if (!first || first.type !== 'text') continue
      const m = TASK_RE.exec(first.content)
      if (!m) continue

      const done = m[1].toLowerCase() === 'x'
      first.content = first.content.slice(m[0].length)
      tokens[i - 2].attrJoin('class', `md-li-task${done ? ' is-done' : ''}`)

      const check = new state.Token('html_inline', '', 0)
      check.content = '<span class="md-check" aria-hidden="true"></span>'
      inline.children.unshift(check)
    }
  })
}
