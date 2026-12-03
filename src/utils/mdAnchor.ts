/**
 * Markdown 高亮的引文锚点：在渲染后的正文里按文字定位批注，并画成 <mark>
 *
 * # 为什么需要它
 * PDF 高亮存矩形、文章高亮存文本偏移，都不适合 Markdown——它可以在应用内
 * 编辑，偏移在改动一个字后全错位。这里用**引文锚点**：选中的文字本身 +
 * 紧邻的前后文。渲染后把正文里全部文本节点拼成一段纯文本（下称"正文文本"），
 * 在其中找到那段文字，再把对应的文本切出来包进 <mark>。
 * 只要被标的那句话还在，前后增删都不影响定位。
 *
 * # 空白不敏感
 * 摘录的每两个相邻字符之间都允许出现任意空白：源文改了排版（多个空行、
 * 缩进变了、换行位置变了）不应让锚点失效。
 *
 * # 找不到怎么办
 * 同一句话出现多次且前后文区分不出、或那句话已被删改——都算"失效"。
 * 宁可标失效，也不把批注画到错误的位置上；失效的批注不丢，由调用方在
 * 侧栏标"未定位"。
 */

/** 正文文本里的一段区间 [起, 止) */
export type Span = [number, number]

/** 定位一条批注所需的全部信息 */
export interface QuoteAnchor {
  id: number
  /** 选中的原文 */
  text: string
  /** 选中文字之前紧邻的字符 */
  prefix: string
  /** 选中文字之后紧邻的字符 */
  suffix: string
}

/** 已定位、已裁剪、按出现顺序排好的一条批注 */
export interface Located {
  anchor: QuoteAnchor
  span: Span
}

/** 把空白串折叠成单个空格：前后文比对时忽略换行与缩进差异 */
function collapse(s: string): string {
  return s.replace(/\s+/g, ' ').trim()
}

/**
 * 摘录 → 匹配正则；摘录全是空白返回 null
 *
 * 摘录的**每两个相邻字符之间**都允许出现任意空白（`\s*`），而不是只在摘录
 * 原有空白的位置放宽。原因是编辑会在任何位置引入或去掉空白：渲染器把段落
 * 内的换行变成一个空格、把表格单元切成相邻的 <td>——原本紧挨着的两个字
 * 之间会多出空白，或者原本有的空白没了。只按摘录原有的空白位置放宽，这两种
 * 情况各漏一种。
 *
 * 按码点拆分：折成 UTF-16 码元会在 emoji 等代理对中间插进 `\s*`，正则就错了。
 * 不会回溯爆炸：`\s*` 只吞空白，而相邻两个字面量夹着的只有一段连续空白，
 * 可行路径实际上是唯一的。
 */
function quoteRegex(quote: string): RegExp | null {
  const chars = [...quote.trim()]
  if (!chars.length) return null
  const pattern = chars.map((c) => c.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('\\s*')
  return new RegExp(pattern, 'g')
}

/** 容器内全部文本节点按文档顺序拼成的纯文本（<mark> 不含文本，不影响它） */
export function flatText(el: HTMLElement): string {
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
  let out = ''
  for (let n = walker.nextNode(); n; n = walker.nextNode()) out += n.textContent ?? ''
  return out
}

/** 文档内某位置（节点 + 偏移）到正文开头的字符数 */
export function offsetFromStart(el: HTMLElement, node: Node, offset: number): number {
  const r = document.createRange()
  r.setStart(el, 0)
  r.setEnd(node, offset)
  return r.toString().length
}

/** 选中 [start, end) 并掐掉首尾空白后得到一条锚点的前后文与摘录 */
export function anchorAt(
  flat: string,
  start: number,
  end: number,
  contextChars: number,
): { text: string; prefix: string; suffix: string } | null {
  let s = start
  let e = end
  // 掐掉首尾空白：带上换行与缩进的摘录既难读，锚点也更容易漂
  while (s < e && /\s/.test(flat[s])) s += 1
  while (e > s && /\s/.test(flat[e - 1])) e -= 1
  if (e <= s) return null
  return {
    text: flat.slice(s, e),
    prefix: flat.slice(Math.max(0, s - contextChars), s),
    suffix: flat.slice(e, e + contextChars),
  }
}

/**
 * 按引文锚点在正文文本里定位，返回 [起, 止)；定位不到返回 null
 *
 * 只有一处命中直接用；多处命中靠前后文区分，区分不出就返回 null。
 */
function resolveAnchor(flat: string, anchor: QuoteAnchor): Span | null {
  const re = quoteRegex(anchor.text)
  if (!re) return null
  const hits: Span[] = []
  for (let m = re.exec(flat); m; m = re.exec(flat)) {
    hits.push([m.index, m.index + m[0].length])
    if (m.index === re.lastIndex) re.lastIndex += 1
  }
  if (!hits.length) return null
  if (hits.length === 1) return hits[0]

  const pre = collapse(anchor.prefix)
  const suf = collapse(anchor.suffix)
  if (!pre && !suf) return null
  // 取上下文的窗口放宽到 2 倍：折叠后窗口可能短于前文本身
  const win = (s: string) => s.length * 2 + 16
  let best: Span | null = null
  let bestScore = 0
  for (const [s, e] of hits) {
    let score = 0
    if (pre && collapse(flat.slice(Math.max(0, s - win(pre)), s)).endsWith(pre)) score += pre.length
    if (suf && collapse(flat.slice(e, e + win(suf))).startsWith(suf)) score += suf.length
    if (score > bestScore) {
      bestScore = score
      best = [s, e]
    }
  }
  return bestScore > 0 ? best : null
}

/**
 * 定位一组批注，并裁掉重叠部分
 *
 * 返回值：`ordered` 是能画的（按出现顺序，区间互不重叠），`lost` 是不能画的
 * id 集合——定位不到的，以及完全被前一条覆盖的。两条高亮叠在同一段文字上时
 * 后画的会把先画的切断，所以按起点排序后用游标裁剪：后一条只画没被占用的部分。
 */
export function locateAll(flat: string, anchors: QuoteAnchor[]): { ordered: Located[]; lost: Set<number> } {
  const lost = new Set<number>()
  const located: Located[] = []
  for (const anchor of anchors) {
    const span = resolveAnchor(flat, anchor)
    if (span) located.push({ anchor, span })
    else lost.add(anchor.id)
  }
  located.sort((a, b) => a.span[0] - b.span[0])

  const ordered: Located[] = []
  let cursor = 0
  for (const item of located) {
    const s = Math.max(item.span[0], cursor)
    const e = item.span[1]
    if (e - s < 1) {
      lost.add(item.anchor.id)
      continue
    }
    ordered.push({ anchor: item.anchor, span: [s, e] })
    cursor = e
  }
  return { ordered, lost }
}

/** 造一个高亮块（样式、属性由调用方决定，这里只管文本与位置） */
export type MarkDecorator = (mark: HTMLElement, anchorId: number) => void

/**
 * 把正文 [start, end) 的文本包进高亮块
 *
 * 选区跨文本节点时（例如中间有个 <strong>）逐段包；同一条批注会出现多个
 * <mark>，靠 `data-ann-id` 归组。段内用 Range.surroundContents 切分，
 * 倒序处理——后一段先切出去，前一段的节点与偏移不受影响。
 *
 * 纯空白的文本节点（块之间的换行）跳过：在它外面包一个空的 <mark> 没有
 * 意义，只会多出一个量不出来的零宽元素。
 */
function paintRange(
  el: HTMLElement,
  start: number,
  end: number,
  anchor: QuoteAnchor,
  decorate: MarkDecorator,
): void {
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
  const portions: { node: Text; s: number; e: number }[] = []
  let acc = 0
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const t = n as Text
    const len = t.data.length
    if (!/^\s*$/.test(t.data)) {
      const s = Math.max(acc, start)
      const e = Math.min(acc + len, end)
      if (s < e) portions.push({ node: t, s: s - acc, e: e - acc })
    }
    acc += len
    if (acc >= end) break
  }
  for (const p of portions.reverse()) {
    const range = document.createRange()
    range.setStart(p.node, p.s)
    range.setEnd(p.node, p.e)
    const mark = document.createElement('mark')
    decorate(mark, anchor.id)
    try {
      range.surroundContents(mark)
    } catch {
      // 跨进了既有 <mark> 的边界：裁剪逻辑已尽量避免，漏网的跳过
    }
  }
}

/** 画一组已裁剪的批注（`el` 的当前内容必须与定位时用的正文文本一致） */
export function paintLocated(
  el: HTMLElement,
  ordered: Located[],
  decorate: MarkDecorator,
): void {
  for (const { anchor, span } of ordered) paintRange(el, span[0], span[1], anchor, decorate)
}
