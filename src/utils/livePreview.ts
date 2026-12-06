/**
 * Live Preview 装饰层：光标不在的那一行隐藏 Markdown 标记、按渲染效果排版
 *
 * # 为什么不是"再写一个渲染器"
 * `preview` 模式已经把整篇渲染成 HTML（`utils/md`，markdown-it）。Live Preview
 * 不是另一套渲染，而是**在同一份源码上**给可见范围贴装饰：标题行放大、`**` 在
 * 光标离开后隐藏、`[[双链]]` 变成一个 chip。源码始终是唯一真相，装饰随时可以
 * 全撤（切到 `source` 模式就是全撤）。
 *
 * # 为什么按"行"决定显隐
 * 光标落在某一行，这一行就露出原始标记——这是 Obsidian 的约定，也是唯一不会让
 * 人失去控制感的做法：要改标记就必须能看见标记。行内其它位置的装饰不受影响。
 *
 * # IME
 * 中文输入法组合期间（`view.composing`）只把已有装饰按变更映射过去，不重新解析。
 * 组合期间文档每个按键都在变，重算会让装饰（以及字号、行高）在候选词上屏前反复
 * 抖动。这是整个 Live Preview 最容易出问题的地方，所以放在最前面处理。
 */
import type { EditorState, Range } from '@codemirror/state'
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from '@codemirror/view'
import { syntaxTree } from '@codemirror/language'

/** 点 chip 时的回调：双链与文章引用各一条 */
export interface LivePreviewHandlers {
  onWikilink?: (title: string) => void
  onArticleRef?: (articleId: number) => void
}

/** 标题节点 → 行装饰类名（`SetextHeading` 是 `===` / `---` 那种写法） */
const HEADING_CLASS: Record<string, string> = {
  ATXHeading1: 'cm-md-h1',
  ATXHeading2: 'cm-md-h2',
  ATXHeading3: 'cm-md-h3',
  ATXHeading4: 'cm-md-h4',
  ATXHeading5: 'cm-md-h5',
  ATXHeading6: 'cm-md-h6',
  SetextHeading1: 'cm-md-h1',
  SetextHeading2: 'cm-md-h2',
}

/** 行内节点 → mark 装饰类名 */
const INLINE_CLASS: Record<string, string> = {
  StrongEmphasis: 'cm-md-strong',
  Emphasis: 'cm-md-em',
  Strikethrough: 'cm-md-strike',
  InlineCode: 'cm-md-code',
}

/** 这些节点的文本是纯标记，光标不在本行时隐藏 */
const MARK_NODES = new Set(['HeaderMark', 'EmphasisMark', 'StrikethroughMark', 'CodeMark', 'QuoteMark'])

/** 代码块里不做任何行内装饰：`**` 在代码里就是两个星号 */
const CODE_NODES = new Set(['FencedCode', 'CodeBlock', 'InlineCode', 'CodeText', 'CodeInfo'])

/** `[[标题]]`：标题里不允许出现方括号与换行，长度上限只是防止一行全是括号时反复回溯 */
const WIKILINK_RE = /\[\[([^[\]\n]{1,200})\]\]/g

/** `[文字](readflow://article/1)`：文章引用的回跳链接 */
const ARTICLE_RE = /\[([^[\]\n]{0,200})\]\(readflow:\/\/article\/(\d+)\)/g

/** 当前光标覆盖的行号集合（选区跨行时每行都算） */
function activeLines(state: EditorState): Set<number> {
  const set = new Set<number>()
  for (const r of state.selection.ranges) {
    const a = state.doc.lineAt(r.from).number
    const b = state.doc.lineAt(r.to).number
    for (let n = a; n <= b; n += 1) set.add(n)
  }
  return set
}

/** 双链 / 文章引用 chip：源码里是一串括号，渲染后是一个可点的词 */
class LinkChip extends WidgetType {
  constructor(
    readonly label: string,
    readonly kind: 'note' | 'article',
    readonly refId: number,
  ) {
    super()
  }

  eq(other: LinkChip): boolean {
    return other.label === this.label && other.kind === this.kind && other.refId === this.refId
  }

  toDOM(): HTMLElement {
    const el = document.createElement('span')
    el.className = `cm-md-chip is-${this.kind}`
    if (this.kind === 'note') {
      el.dataset.wikilink = this.label
      el.textContent = this.label
    } else {
      el.dataset.rfRef = `readflow://article/${this.refId}`
      el.textContent = this.label || '原文'
    }
    el.title = this.kind === 'note' ? `笔记：${this.label}` : '打开原文'
    return el
  }

  /** 让 mousedown 能冒到编辑器的处理器上（返回 true 会由 CM 吞掉事件） */
  ignoreEvent(): boolean {
    return false
  }
}

/** 该位置是否落在代码节点里（代码里不识别双链） */
function inCode(state: EditorState, pos: number): boolean {
  for (let node = syntaxTree(state).resolveInner(pos, 1); node; node = node.parent!) {
    if (CODE_NODES.has(node.name)) return true
    if (!node.parent) break
  }
  return false
}

/** 扫可见范围内的双链与文章引用，贴 chip 或（光标在本行时）保持源码 */
function scanLinks(state: EditorState, from: number, to: number, active: Set<number>, out: Range<Decoration>[]): void {
  const text = state.sliceDoc(from, to)

  for (const m of text.matchAll(WIKILINK_RE)) {
    const start = from + (m.index ?? 0)
    if (active.has(state.doc.lineAt(start).number)) continue
    if (inCode(state, start)) continue
    out.push(
      Decoration.replace({
        widget: new LinkChip(m[1].trim(), 'note', 0),
      }).range(start, start + m[0].length),
    )
  }

  for (const m of text.matchAll(ARTICLE_RE)) {
    const start = from + (m.index ?? 0)
    if (active.has(state.doc.lineAt(start).number)) continue
    if (inCode(state, start)) continue
    out.push(
      Decoration.replace({
        widget: new LinkChip(m[1].trim(), 'article', Number(m[2])),
      }).range(start, start + m[0].length),
    )
  }
}

/** 重算可见范围的装饰 */
function build(view: EditorView): DecorationSet {
  const { state } = view
  const active = activeLines(state)
  const out: Range<Decoration>[] = []

  for (const { from, to } of view.visibleRanges) {
    syntaxTree(state).iterate({
      from,
      to,
      enter: (node) => {
        const heading = HEADING_CLASS[node.name]
        if (heading) {
          out.push(Decoration.line({ class: heading }).range(state.doc.lineAt(node.from).from))
          return
        }

        if (node.name === 'Blockquote') {
          const first = state.doc.lineAt(node.from).number
          const last = state.doc.lineAt(node.to).number
          for (let n = first; n <= last; n += 1) {
            out.push(Decoration.line({ class: 'cm-md-quote' }).range(state.doc.line(n).from))
          }
          return
        }

        if (node.name === 'FencedCode' || node.name === 'CodeBlock') {
          const first = state.doc.lineAt(node.from).number
          const last = state.doc.lineAt(node.to).number
          for (let n = first; n <= last; n += 1) {
            out.push(Decoration.line({ class: 'cm-md-codeblock' }).range(state.doc.line(n).from))
          }
          return false
        }

        const inline = INLINE_CLASS[node.name]
        if (inline) {
          if (node.from < node.to) out.push(Decoration.mark({ class: inline }).range(node.from, node.to))
          return
        }

        if (MARK_NODES.has(node.name) && node.from < node.to) {
          if (!active.has(state.doc.lineAt(node.from).number)) {
            out.push(Decoration.replace({}).range(node.from, node.to))
          }
        }
      },
    })

    scanLinks(state, from, to, active, out)
  }

  // 同一位置的 replace 与 mark 会撞（例如 `**粗**` 的标记段），sort 后由 CM 按 side 处理
  return Decoration.set(out, true)
}

/**
 * Live Preview 扩展
 *
 * @param handlers - chip 点击回调（不传则 chip 不可点）
 */
export function livePreview(handlers: LivePreviewHandlers = {}) {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet
      /** 上一帧是否在输入法组合中：组合结束后要补一次重算 */
      private composing = false

      constructor(view: EditorView) {
        this.decorations = build(view)
      }

      update(u: ViewUpdate) {
        if (u.view.composing) {
          // 组合期间只做位置映射：重算会让字号/行高在候选词上屏前抖动
          this.composing = true
          this.decorations = this.decorations.map(u.changes)
          return
        }
        const settled = this.composing
        this.composing = false
        if (!u.docChanged && !u.selectionSet && !u.viewportChanged && !settled) return
        this.decorations = build(u.view)
      }
    },
    {
      decorations: (v) => v.decorations,
      eventHandlers: {
        mousedown(event) {
          const target = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-wikilink], [data-rf-ref]')
          if (!target) return false
          event.preventDefault()
          if (target.dataset.wikilink) {
            handlers.onWikilink?.(target.dataset.wikilink)
          } else {
            const m = /(\d+)/.exec(target.dataset.rfRef ?? '')
            if (m) handlers.onArticleRef?.(Number(m[1]))
          }
          return true
        },
      },
    },
  )
}
