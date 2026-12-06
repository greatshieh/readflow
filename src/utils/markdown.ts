/**
 * Markdown 渲染入口
 *
 * # 职责
 * 把研究报告 / 笔记 / AI 回答等 Markdown 渲染为安全 HTML 字符串，供模板 `v-html` 消费。
 *
 * # 安全模型
 * markdown-it 以 `html: false` 运行：原始 HTML 不解析、文本由库转义，输出只有本
 * 项目自己注册的标签。因此 `v-html` 不需要 DOMPurify。
 * 唯一的例外是 Markdown 语法能产出的 `<img>` —— 它的 `src` 在 `md/image.ts` 里
 * 单独过白名单（笔记目录内的相对路径 / http(s) 外链），其余一律降级为文字。
 *
 * # 结构
 * 真正的解析与渲染在 `utils/md/`：
 * - `index.ts` 装配实例（单例，只装配一次）
 * - `classContract.ts` 把输出对齐到既有 CSS 类名契约
 * - `wikilink.ts` / `readflowRef.ts` / `callout.ts` / `taskList.ts` / `image.ts` 各管一类语法
 * - `quote.ts` 让引用块内部结构回到 `<br>` 连接
 * 本文件只保留两件**预处理**：剥 YAML frontmatter、剥整行 HTML 注释。
 *
 * # 为什么预处理留在库外
 * `projection.rs` 用 `<!-- readflow:begin:summary -->` 这类注释把文章导出件分成
 * "机器块"与"用户书写区"。库不认识这个约定，注释在预览里会变成一行行可见文本。
 * 这一步按行做（并跳过围栏代码块），只有独立成行的注释才算标记。
 */

import { render } from './md'
import { stripFrontmatter } from './reportMarkdown'

/** 渲染选项 */
export interface RenderOptions {
  /**
   * 当前文本所属的笔记目录（相对笔记根目录，`/` 分隔，根目录为空串）
   *
   * 只影响图片：`![](附件/a.png)` 会被解析成 `readflow-asset://` 开头的 URL。
   * 报告、AI 回答等不带图片的场景可以不传。
   */
  baseDir?: string
}

/**
 * 剥掉整行的 HTML 注释
 *
 * 一次性做全文正则替换，会把代码块里合法的 `<!-- ... -->` 也吃掉（写前端的笔记里
 * 出现 HTML 注释很正常）。按行处理 + 围栏状态可以精确到"只有独立成行的注释才算标记"。
 * 代价是同一行里注释后面的文字会一并丢弃——那种写法在导出件里不存在，用户手写也罕见。
 *
 * @param lines - 按行切分的正文
 * @returns 去掉注释行后的正文行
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
 * @param src - 完整 Markdown 文本（可含 frontmatter）
 * @param opts - 渲染选项（图片路径解析需要 `baseDir`）
 * @returns 可直接 `v-html` 的 HTML 字符串
 */
export function renderMarkdown(src: string, opts?: RenderOptions): string {
  const body = stripFrontmatter(src).trim()
  const lines = stripCommentLines(body.split('\n'))
  return render(lines.join('\n'), { baseDir: opts?.baseDir ?? '' }).trim()
}
