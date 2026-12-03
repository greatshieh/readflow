/**
 * 轻量 Markdown 渲染器（零依赖）
 *
 * # 职责
 * 把研究报告 / AI 摘要等自生成 Markdown 渲染为安全 HTML 字符串，供模板 `v-html` 消费。
 *
 * # 安全模型
 * - 所有文档文本先经 `escapeHtml` 转义再拼接，绝不保留原始 HTML 标签；
 * - 仅输出本函数自己生成的标签（h1–h3 / p / ul / li / blockquote / a / code / strong / em / del / 自定义 callout 容器）；
 * - 链接 URL 经 `sanitizeUrl` 协议白名单校验（仅 http/https/mailto），非法 URL 退化为纯文本。
 * 因此 `v-html` 无需 DOMPurify 即可安全使用。
 *
 * # 支持的语法子集（对齐 ReadFlow 报告实际产出）
 * - 标题：`#` / `##` / `###`
 * - 行内：`**加粗**` / `*斜体*` / `_斜体_` / `` `代码` `` / `~~删除线~~`
 * - 链接：`[文字](url)`；`readflow://article/N` 渲染成应用内引用 chip（不产生 href）
 * - 双链：`[[标题]]` / `[[标题|别名]]` 渲染成可点 chip（`data-wikilink`，点击由宿主委托）
 * - 无序列表：`-` / `*`（支持缩进嵌套）；`- [ ]` / `- [x]` 渲染成任务项
 * - 有序列表：`1.` `2.`（与无序列表共用解析器）
 * - 代码块：围栏 `\`\`\`` / `~~~`（内容整体转义，不做行内处理、不做语法高亮）
 * - 表格：GFM 管道表格，支持 `:---` / `:---:` / `---:` 三种对齐
 * - 引用块：`>`；首行 `> [!type]` 识别为 Obsidian callout，渲染成带类型徽标的卡片
 * - 段落：连续非空行，空行分隔
 *
 * # 2026-12 扩了四样（表格 / 代码块 / 任务列表 / 双链 chip）
 * 原先的语法子集是照着"报告实际产出"裁的，够用即止。笔记功能要求它能渲染用户
 * 自己写的东西——而人写 Markdown 一定会用表格、代码块和待办。四样都是**新增分支**，
 * 既有报告用不到这些语法，所以渲染结果不变：所有新分支都以"下一行/首字符"的
 * 特征为触发条件，普通段落、列表、引用块的走法一条都没动。
 */

import { stripFrontmatter } from './reportMarkdown'

/** Obsidian callout 类型 → 中文徽标文案 */
const CALLOUT_LABELS: Record<string, string> = {
  summary: '摘要',
  info: '提示',
  // danger / warning / note 三档给"周期报告的要点三级"用：
  // 高→红、中→黄、低→蓝（见 `styles/report-content.css` 与设计文档 §4.2.4）。
  // 三个语义名借 Obsidian 的既有类型而不是自定义 `[!point-high]`——
  // 自定义类型在 Obsidian 里会退化成裸标签，导出到别处就丢了语义。
  // 全库原本没有任何内容使用这三个类型（已核实），改文案不影响既有报告。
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

/**
 * HTML 转义
 *
 * @param s - 原始文本
 * @returns 转义后的文本（& < > " ' 均被替换）
 */
function escapeHtml(s: string): string {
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
 * @param url - 原始 URL 字符串
 * @returns 安全则返回原串，否则返回 null（调用方降级为纯文本）
 */
function sanitizeUrl(url: string): string | null {
  const u = url.trim()
  return /^(https?:|mailto:)/i.test(u) ? u : null
}

/**
 * 行内渲染：加粗 / 斜体 / 代码 / 删除线 / 链接 / 双链
 *
 * 顺序经过权衡：先处理双链与代码（内部可能含 `*`/`~` 符号），再处理链接，
 * 最后做强调，避免强调正则误伤已生成的标签内容。
 *
 * @param text - 一段纯文本（尚未转义）
 * @returns 转义并嵌入安全标签后的 HTML 片段
 */
function renderInline(text: string): string {
  let s = escapeHtml(text)
  // 双链 [[标题]] → 可点 chip。`|别名` 只保留标题部分作为链接目标、别名作为显示文本，
  // 与 Obsidian 的语义一致：链接身份是标题，显示可以不同。
  s = s.replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, (_m, target: string, alias?: string) => {
    const t = target.trim()
    const label = (alias ?? target).trim()
    return `<a class="md-wikilink" data-wikilink="${t}" title="链到：${t}">${label}</a>`
  })
  // 行内代码（先于链接 / 强调，避免内部符号被误处理）
  s = s.replace(/`([^`]+)`/g, (_m, code: string) => `<code>${code}</code>`)
  // 应用内引用 readflow://article/N?h=M → chip 而不是 <a href>：
  // 这种 scheme 没有注册协议处理器，写成 href 在 WebView 里点了毫无反应，
  // 而且会被当外链拦截。data 属性交给宿主决定跳哪。
  s = s.replace(
    /\[([^\]]+)\]\((readflow:\/\/[^)\s]+)\)/g,
    (_m, label: string, url: string) =>
      `<a class="md-rf-ref" data-rf-ref="${url}" title="引用的原文">${label}</a>`,
  )
  // 链接 [文字](url)
  s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (m, label: string, url: string) => {
    const safe = sanitizeUrl(url)
    return safe ? `<a href="${safe}" target="_blank" rel="noopener noreferrer">${label}</a>` : m
  })
  // 加粗 **x**
  s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
  // 删除线 ~~x~~
  s = s.replace(/~~([^~]+)~~/g, '<del>$1</del>')
  // 斜体 *x*（前后不是 *，避免与加粗冲突）
  s = s.replace(/(^|[^*])\*([^*\n]+)\*(?!\*)/g, '$1<em>$2</em>')
  // 斜体 _x_（前后不是单词字符，避免误伤 snake_case）
  s = s.replace(/(^|[^\w])_([^_\n]+)_(?!\w)/g, '$1<em>$2</em>')
  return s
}

/**
 * 取一行的前导空白宽度（制表符按 2 计，整体以空格数近似）
 *
 * @param line - 单行文本
 * @returns 缩进空格数
 */
function indentOf(line: string): number {
  const lead = line.length - line.trimStart().length
  const tabs = (line.slice(0, lead).match(/\t/g) || []).length
  return lead + tabs
}

/**
 * 解析引用块 / callout
 *
 * 从 `start` 开始收集所有连续以 `>` 开头的行；若首行匹配 `[!type]` 则按 callout
 * 渲染（类型徽标 + 标题 + 后续正文），否则按普通引用块渲染。
 *
 * @param lines - 全文按行切分
 * @param start - 引用块起始行索引
 * @returns [HTML 字符串, 下一处处理的行索引]
 */
function parseQuote(lines: string[], start: number): [string, number] {
  const buf: string[] = []
  let i = start
  while (i < lines.length && /^\s*>/.test(lines[i])) {
    buf.push(lines[i].replace(/^\s*>\s?/, ''))
    i++
  }
  const first = buf[0] ?? ''
  const cm = /^\[!(\w+)\]\s*(.*)$/.exec(first)
  if (cm) {
    const type = cm[1].toLowerCase()
    const title = cm[2].trim()
    const body = buf
      .slice(1)
      .map((l) => `<p class="md-callout-p">${renderInline(l)}</p>`)
      .join('')
    const label = CALLOUT_LABELS[type] ?? type
    const head = `<div class="md-callout-head"><span class="md-callout-badge md-callout-badge-${type}">${label}</span></div>`
    // 标题与徽标文案相同时不重复渲染：周期报告的要点写成 `> [!danger] 重点`，
    // 徽标已经说了"重点"，再来一行标题会变成"重点 重点"。
    // 保留标题本身是有价值的——导出的 md 在 Obsidian 里要靠它显示级别名。
    const showTitle = title !== '' && title !== label
    const titleHtml = showTitle ? `<p class="md-callout-title">${renderInline(title)}</p>` : ''
    return [`<div class="md-callout md-callout-${type}">${head}${titleHtml}${body}</div>`, i]
  }
  const inner = buf.map((l) => renderInline(l)).join('<br>')
  return [`<blockquote class="md-quote">${inner}</blockquote>`, i]
}

/**
 * 解析缩进段落（列表项内、比基准缩进更深的普通文本）
 *
 * @param lines - 全文按行切分
 * @param start - 段落起始行索引
 * @param baseIndent - 基准缩进（更深才属于本段落）
 * @returns [HTML 字符串, 下一处处理的行索引]
 */
function parseIndentedParagraph(
  lines: string[],
  start: number,
  baseIndent: number,
): [string, number] {
  const buf: string[] = []
  let i = start
  while (i < lines.length) {
    const cl = lines[i]
    if (cl.trim() === '') break
    if (indentOf(cl) <= baseIndent) break
    if (/^\s*[-*]\s+/.test(cl) || /^\s*>/.test(cl)) break
    buf.push(cl.trim())
    i++
  }
  return [`<p class="md-p md-indented">${renderInline(buf.join(' '))}</p>`, i]
}

/**
 * 解析无序列表（含缩进嵌套）
 *
 * 收集与 `baseIndent` 同缩进的若干 `-`/`*` 条目；条目下方更深缩进的内容
 * （嵌套 callout / 子列表 / 缩进段落）作为该条目的子节点。
 *
 * @param lines - 全文按行切分
 * @param start - 列表起始行索引
 * @param baseIndent - 当前层级的缩进宽度
 * @returns [HTML 字符串, 下一处处理的行索引]
 */
/**
 * 列表起始行的识别
 *
 * 无序 `-` / `*` / `+`，有序 `1.` / `2)`。任务项是无序列表的一种
 * （`- [ ] xxx`），不单独占一个分支——它和普通条目共享缩进与嵌套规则。
 */
const UL_RE = /^(\s*)[-*+]\s+(.*)$/
const OL_RE = /^(\s*)\d+[.)]\s+(.*)$/

function isListStart(line: string): boolean {
  return UL_RE.test(line) || OL_RE.test(line)
}

function parseList(lines: string[], start: number, baseIndent: number): [string, number] {
  const items: string[] = []
  const ordered = OL_RE.test(lines[start]) && !UL_RE.test(lines[start])
  const tag = ordered ? 'ol' : 'ul'
  let i = start
  while (i < lines.length) {
    const line = lines[i]
    const m = ordered ? OL_RE.exec(line) : UL_RE.exec(line)
    if (!m) break
    const indent = m[1].length
    if (indent < baseIndent) break
    if (indent > baseIndent) break // 更深层由上一层作为子内容处理

    const raw = m[2].trim()
    // 任务项：`[ ]` 未完成 / `[x]` 已完成。第三格是给"没有 checkbox 的渲染器"
    // （Obsidian 之外的 Markdown 阅读器）的兜底，这里用 span 画，不用 input——
    // 预览是只读的，可点的 checkbox 会让人以为点了能改文件。
    const task = /^\[([ xX])\]\s+(.*)$/.exec(raw)
    let item: string
    if (task) {
      const done = task[1].toLowerCase() === 'x'
      item = `<li class="md-li md-li-task${done ? ' is-done' : ''}"><span class="md-check" aria-hidden="true"></span>${renderInline(task[2].trim())}`
    } else {
      item = `<li class="md-li">${renderInline(raw)}`
    }
    i++

    const children: string[] = []
    while (i < lines.length) {
      const cl = lines[i]
      if (cl.trim() === '') {
        // 空行：若下一行是更深子内容则跳过，否则结束本条目
        const nxt = lines[i + 1] ?? ''
        if (/^\s{2,}\S/.test(nxt)) {
          i++
          continue
        }
        break
      }
      if (indentOf(cl) > baseIndent) {
        if (/^\s*>/.test(cl)) {
          const [q, ni] = parseQuote(lines, i)
          children.push(q)
          i = ni
        } else if (isListStart(cl)) {
          const [sub, ni] = parseList(lines, i, indentOf(cl))
          children.push(sub)
          i = ni
        } else {
          const [p, ni] = parseIndentedParagraph(lines, i, baseIndent)
          children.push(p)
          i = ni
        }
      } else {
        break
      }
    }
    if (children.length) item += `<div class="md-li-children">${children.join('')}</div>`
    item += '</li>'
    items.push(item)
  }
  return [`<${tag} class="md-${tag}">${items.join('')}</${tag}>`, i]
}

/**
 * 表格起始判断：当前行含 `|`，且下一行是分隔行
 *
 * 只看"含 |"会把正文里的 `a | b` 误判成表格，所以必须要求下一行是
 * `| --- | :---: |` 这种形状——那才是 GFM 的表格声明。
 */
function isTableStart(lines: string[], i: number): boolean {
  const head = lines[i]
  if (!head || !head.includes('|')) return false
  const sep = lines[i + 1]
  if (!sep || !sep.includes('-')) return false
  const cells = splitRow(sep)
  const heads = splitRow(head)
  return cells.length >= 1 && cells.length === heads.length && cells.every((c) => /^:?-{2,}:?$/.test(c))
}

function splitRow(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split('|')
    .map((c) => c.trim())
}

/** 解析 GFM 管道表格 */
function parseTable(lines: string[], start: number): [string, number] {
  const heads = splitRow(lines[start])
  const aligns = splitRow(lines[start + 1]).map((c) => {
    const left = c.startsWith(':')
    const right = c.endsWith(':')
    return left && right ? 'center' : right ? 'right' : left ? 'left' : ''
  })
  const th = heads
    .map((h, i) => `<th${aligns[i] ? ` style="text-align:${aligns[i]}"` : ''}>${renderInline(h)}</th>`)
    .join('')
  let i = start + 2
  const rows: string[] = []
  while (i < lines.length && lines[i].trim() !== '' && lines[i].includes('|')) {
    const cells = splitRow(lines[i])
    const tds = heads
      .map((_, ci) => {
        const v = cells[ci] ?? ''
        return `<td${aligns[ci] ? ` style="text-align:${aligns[ci]}"` : ''}>${renderInline(v)}</td>`
      })
      .join('')
    rows.push(`<tr>${tds}</tr>`)
    i++
  }
  const html = `<div class="md-table-wrap"><table class="md-table"><thead><tr>${th}</tr></thead><tbody>${rows.join('')}</tbody></table></div>`
  return [html, i]
}

/**
 * 剥掉整行的 HTML 注释
 *
 * `projection.rs` 用 `<!-- readflow:begin:summary -->` 这类注释把文章导出件分成
 * "机器块"与"用户书写区"。在 Obsidian 里注释天然不可见，但 Markdown 渲染器面对的是
 * 纯文本——不剥掉，预览区就会在每段正文前后各多出一行 `<!-- readflow:begin:... -->`。
 *
 * # 为什么按行处理、且跳过围栏代码块
 * 一次性做全文正则替换，会把代码块里合法的 `<!-- ... -->` 也吃掉（写前端的笔记里
 * 出现 HTML 注释很正常）。按行处理 + 围栏状态可以精确到"只有独立成行的注释才算标记"。
 * 代价是同一行里注释后面的文字会一并丢弃——那种写法在导出件里不存在，用户手写也罕见。
 */
function stripCommentLines(lines: string[]): string[] {
  const out: string[] = []
  let inComment = false
  let inFence = false
  for (const line of lines) {
    const t = line.trim()
    if (/^(`{3,}|~{3,})/.test(t)) {
      inFence = !inFence
      out.push(line)
      continue
    }
    if (inFence) {
      out.push(line)
      continue
    }
    if (inComment) {
      if (t.includes('-->')) inComment = false
      continue
    }
    if (t.startsWith('<!--')) {
      if (!t.includes('-->')) inComment = true
      continue
    }
    out.push(line)
  }
  return out
}

/**
 * 把 Markdown 文本渲染为安全 HTML
 *
 * 先剥离 YAML frontmatter（展示层不需要），再按行做块级解析，
 * 行内片段经 `renderInline` 处理。
 *
 * @param src - 完整 Markdown 文本
 * @returns 可直接 `v-html` 的 HTML 字符串
 */
export function renderMarkdown(src: string): string {
  const body = stripFrontmatter(src).trim()
  const lines = stripCommentLines(body.split('\n'))
  const out: string[] = []
  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    if (line.trim() === '') {
      i++
      continue
    }
    // 围栏代码块。必须最先判断：代码块里的 `#` / `>` / `-` / `|` 全是字面量，
    // 若让它落到后面的分支上，一段 shell 会被渲染成标题和列表。
    const fence = /^\s*(`{3,}|~{3,})(.*)$/.exec(line)
    if (fence) {
      const mark = fence[1]
      const lang = fence[2].trim()
      const buf: string[] = []
      i++
      while (i < lines.length && !lines[i].trim().startsWith(mark)) {
        buf.push(lines[i])
        i++
      }
      i++ // 跳过闭合围栏（文档末尾未闭合时 i 会越界，while 条件自然挡住）
      const langAttr = lang ? ` data-lang="${escapeHtml(lang)}"` : ''
      out.push(
        `<pre class="md-pre"><code${langAttr}>${escapeHtml(buf.join('\n'))}</code></pre>`,
      )
      continue
    }
    // 标题（到 h6：笔记里用 h4 分小节很常见）
    const h = /^(#{1,6})\s+(.*)$/.exec(line)
    if (h) {
      const level = h[1].length
      out.push(`<h${level} class="md-h md-h${level}">${renderInline(h[2].trim())}</h${level}>`)
      i++
      continue
    }
    // 表格（必须先于段落：表头行本身就是一行含 | 的普通文本）
    if (isTableStart(lines, i)) {
      const [html, next] = parseTable(lines, i)
      out.push(html)
      i = next
      continue
    }
    // 引用块 / callout
    if (/^\s*>/.test(line)) {
      const [html, next] = parseQuote(lines, i)
      out.push(html)
      i = next
      continue
    }
    // 列表（有序 / 无序 / 任务项共用）
    if (isListStart(line)) {
      const [html, next] = parseList(lines, i, indentOf(line))
      out.push(html)
      i = next
      continue
    }
    // 段落：连续非空、非块起始的行
    const para: string[] = []
    while (
      i < lines.length &&
      lines[i].trim() !== '' &&
      !/^\s*(`{3,}|~{3,})/.test(lines[i]) &&
      !/^#{1,6}\s+/.test(lines[i]) &&
      !/^\s*>/.test(lines[i]) &&
      !isListStart(lines[i]) &&
      !isTableStart(lines, i)
    ) {
      para.push(lines[i].trim())
      i++
    }
    if (para.length) out.push(`<p class="md-p">${renderInline(para.join(' '))}</p>`)
  }
  return out.join('\n')
}
