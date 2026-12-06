/**
 * 批注在源码上的高亮：把引文锚点映射成 CodeMirror 的 mark 装饰
 *
 * # 与 preview 模式共用一套锚点
 * 后端存的是 `QuoteAnchor`（选中文字 + 前后各 32 字），与"怎么画"无关。preview
 * 模式在渲染后的 DOM 里按文字定位（`utils/mdAnchor.ts`），Live Preview 在源码上
 * 定位——两条路径吃同一份数据，所以 live 里建的批注切到 preview 也能看到，
 * 反之亦然。
 *
 * # 为什么要剥掉标记字符
 * 源码里 `**重要**` 的文本是 `**重要**`，渲染后是 `重要`。在 live 里划选拿到的
 * 是带星号的源码，直接当锚点去 preview 里找就永远找不到。这里建一张
 * "纯文本 → 源码偏移"的映射表：剥掉 `* _ ~ \` [ ]` 之后再做定位，两边就对齐了。
 *
 * # 定位不到
 * 与 preview 一致：宁可标"未定位"，也不把高亮画到错误的句子上。失配的 id 通过
 * `onLost` 回调交给侧栏。
 */
import type { EditorState, Range, StateEffectType } from '@codemirror/state'
import { StateEffect as Effect, StateField } from '@codemirror/state'
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from '@codemirror/view'
import { anchorAt, locateAll, type QuoteAnchor } from './mdAnchor'

/** 画高亮需要的批注字段（与 `DocAnnotation` 的子集） */
export interface AnnMark {
  id: number
  text: string
  prefix: string
  suffix: string
  color: string
  note: string
}

interface AnnState {
  items: AnnMark[]
  activeId: number | null
}

/** 整组批注换掉（切笔记、增删改） */
export const setAnnotations: StateEffectType<AnnMark[]> = Effect.define<AnnMark[]>()

/** 高亮侧栏展开的条目：对应的 mark 加一圈描边 */
export const setActiveAnn: StateEffectType<number | null> = Effect.define<number | null>()

const annField = StateField.define<AnnState>({
  create: () => ({ items: [], activeId: null }),
  update(value, tr) {
    let next = value
    for (const e of tr.effects) {
      if (e.is(setAnnotations)) next = { ...next, items: e.value }
      else if (e.is(setActiveAnn)) next = { ...next, activeId: e.value }
    }
    return next
  },
})

/** 定位过程中会被剥掉的字符：行内标记与双链括号 */
const STRIP = new Set(['*', '_', '~', '`', '[', ']'])

/**
 * 源码 → 纯文本，并保留双向映射
 *
 * `map[i]` 是纯文本第 i 个字符在源码里的下标，末尾多一项指向 `text.length`；
 * `rev[j]` 是源码第 j 个位置对应到纯文本的下标（被剥掉的字符取它前一个位置）。
 */
function flatOfDoc(text: string): { flat: string; map: number[]; rev: number[] } {
  let flat = ''
  const map: number[] = []
  const rev = new Array<number>(text.length + 1)
  for (let i = 0; i < text.length; i += 1) {
    rev[i] = flat.length
    const c = text[i]
    if (STRIP.has(c)) continue
    map.push(i)
    flat += c
  }
  rev[text.length] = flat.length
  map.push(text.length)
  return { flat, map, rev }
}

/** 一次定位的产出：装饰、可滚动区间、失配 id */
interface Built {
  set: DecorationSet
  ranges: Map<number, { from: number; to: number }>
  lost: Set<number>
}

/**
 * 引文锚点 → 源码区间
 *
 * 先把源码剥成纯文本（`flatOfDoc`），用与 preview 模式完全相同的 `locateAll`
 * 定位，再映射回源码下标。
 *
 * @param state - 编辑器状态
 * @param anchors - 待定位的批注
 */
function locateInSource(
  state: EditorState,
  anchors: QuoteAnchor[],
): { ranges: Map<number, { from: number; to: number }>; lost: Set<number> } {
  const ranges = new Map<number, { from: number; to: number }>()
  if (!anchors.length) return { ranges, lost: new Set() }

  const { flat, map } = flatOfDoc(state.doc.toString())
  const { ordered, lost } = locateAll(flat, anchors)
  for (const { anchor, span } of ordered) {
    const from = map[span[0]]
    // 结束位置取"最后一个字符的下标 + 1"，跨过被剥掉的收尾标记（`**`）
    const to = map[span[1] - 1] + 1
    if (from === undefined || to <= from) {
      lost.add(anchor.id)
      continue
    }
    ranges.set(anchor.id, { from, to })
  }
  return { ranges, lost }
}

/**
 * 在源码上给一组批注算装饰
 *
 * 定位一次同时产出三样东西（装饰 / 区间 / 失配），调用方不用重扫一遍文档。
 */
function build(state: EditorState, info: AnnState): Built {
  if (!info.items.length) return { set: Decoration.none, ranges: new Map(), lost: new Set() }

  const { ranges, lost } = locateInSource(
    state,
    info.items.map((a) => ({ id: a.id, text: a.text, prefix: a.prefix, suffix: a.suffix })),
  )

  const out: Range<Decoration>[] = []
  for (const [id, span] of ranges) {
    const item = info.items.find((a) => a.id === id)
    const active = info.activeId === id ? ' is-active' : ''
    out.push(
      Decoration.mark({
        class: `cm-ann cm-ann-${item?.color ?? 'yellow'}${active}`,
        // data-ann-id 供点击时回连侧栏（装饰本身拿不到 id）
        attributes: item?.note.trim()
          ? { 'data-ann-id': String(id), title: item.note }
          : { 'data-ann-id': String(id) },
      }).range(span.from, span.to),
    )
  }

  return { set: Decoration.set(out, true), ranges, lost }
}

/**
 * 批注装饰扩展
 *
 * @param onLost - 失配 id 集合变化时调用（空集合表示全部定位成功）
 * @param onLocated - 定位成功的区间，供"点侧栏滚到高亮"用
 */
export function annotationMarks(
  onLost: (lost: Set<number>) => void,
  onLocated: (ranges: Map<number, { from: number; to: number }>) => void,
) {
  /** 上一轮报告过的失配集合：避免每次按键都往 Vue 里塞一个新 Set */
  let lastLost = ''

  return [
    annField,
    ViewPlugin.fromClass(
      class {
        decorations: DecorationSet
        /** 上一帧是否在输入法组合中：组合结束后要补一次重定位 */
        private composing = false

        constructor(view: EditorView) {
          this.decorations = this.rebuild(view)
        }

        update(u: ViewUpdate) {
          if (u.view.composing) {
            // 组合期间只映射位置，等上屏后再重新定位
            this.composing = true
            this.decorations = this.decorations.map(u.changes)
            return
          }
          const info = u.state.field(annField)
          const prev = u.startState.field(annField)
          const settled = this.composing
          this.composing = false
          if (!u.docChanged && info === prev && !u.viewportChanged && !settled) return
          this.decorations = this.rebuild(u.view)
        }

        private rebuild(view: EditorView): DecorationSet {
          const { set, ranges, lost } = build(view.state, view.state.field(annField))
          onLocated(ranges)
          const key = [...lost].sort((a, b) => a - b).join(',')
          if (key !== lastLost) {
            lastLost = key
            onLost(lost)
          }
          return set
        }
      },
      { decorations: (v) => v.decorations },
    ),
  ]
}

/**
 * 从源码选区造一条引文锚点
 *
 * 与 preview 模式的区别只在"取哪段文本"：这里是源码（剥掉标记后的纯文本），
 * preview 是渲染后的正文文本。剥完两边是同一句话。
 *
 * @param state - 编辑器状态
 * @param from - 选区起点
 * @param to - 选区终点
 * @param contextChars - 前后各取多少字
 */
export function anchorFromSource(
  state: EditorState,
  from: number,
  to: number,
  contextChars: number,
): { text: string; prefix: string; suffix: string } | null {
  const { flat, rev } = flatOfDoc(state.doc.toString())
  const s = rev[Math.min(from, state.doc.length)]
  const e = rev[Math.min(to, state.doc.length)]
  if (e <= s) return null
  return anchorAt(flat, s, e, contextChars)
}
