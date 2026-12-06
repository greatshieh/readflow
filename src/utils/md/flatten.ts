/**
 * 段落流拍平：引用块与列表项内的段落不包 `<p>`
 *
 * # 为什么要这么做
 * 旧渲染器把引用块整段当一坨文本：`<blockquote class="md-quote">a<br>b</blockquote>`，
 * 列表项里也从不出 `<p>`。markdown-it 按 CommonMark 输出 `<p>`——而 `.rc p` 有
 * 0.5em 外边距，引用块与列表会立刻变高变散，报告的观感全变。
 *
 * 这里把**引用块 / 列表项的直接子段落**标上 `flat`：渲染时省掉 `<p>` 外壳，
 * 段内软换行升级成 `<br>`，段与段之间由 `paragraph_close` 补一个 `<br>`
 * （见 `classContract.ts` 的前瞻判断，避免最后一个段落多出 `<br>`）。
 *
 * # 为什么在 `inline` 之后
 * 软换行是 inline 解析的产物（`softbreak` token），早于它跑就看不到这些 token。
 */

import type MarkdownIt from 'markdown-it'

/** 段落 token 上挂的标记 */
export interface FlatMeta {
  /** 该段落是引用块 / 列表项的直接子级，不包 `<p>` */
  flat: boolean
}

/** 会让段落"拍平"的容器 */
const FLATTEN_CONTAINERS = new Set(['blockquote_open', 'list_item_open'])

/**
 * 注册段落流拍平
 *
 * @param md - markdown-it 实例
 */
export function flattenPlugin(md: MarkdownIt): void {
  md.core.ruler.after('inline', 'readflow_flatten', (state) => {
    const tokens = state.tokens
    /** 当前嵌套的容器层级栈（进入时记 level，退出时弹栈） */
    const levels: number[] = []

    for (let i = 0; i < tokens.length; i++) {
      const t = tokens[i]
      if (FLATTEN_CONTAINERS.has(t.type)) {
        levels.push(t.level)
        continue
      }
      if (t.type === 'blockquote_close' || t.type === 'list_item_close') {
        levels.pop()
        continue
      }
      if (t.type !== 'paragraph_open') continue
      const inline = tokens[i + 1]

      // callout 的正文段落保留 `<p class="md-callout-p">`，但行间仍要换行。
      // 这一条要排在容器判断之前：顶层 callout 不在任何引用块 / 列表里
      if (t.attrGet('class') === 'md-callout-p') {
        if (inline?.type === 'inline') softenToBr(inline.children)
        continue
      }
      if (levels.length === 0) continue

      // 只认容器的**直接子级**：引用里套的列表、列表里套的引用各自处理
      if (t.level === levels[levels.length - 1] + 1) {
        t.meta = { flat: true } satisfies FlatMeta
        const close = tokens[i + 2]
        if (close?.type === 'paragraph_close') close.meta = { flat: true } satisfies FlatMeta
        if (inline?.type === 'inline') softenToBr(inline.children)
      }
    }
  })
}

/**
 * 软换行 → 硬换行
 *
 * @param children - 行内 token 列表（原地修改）
 */
function softenToBr(children: import('markdown-it').Token[] | null): void {
  for (const child of children ?? []) {
    if (child.type === 'softbreak') child.type = 'hardbreak'
  }
}
