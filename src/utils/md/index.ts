/**
 * Markdown 渲染实例
 *
 * # 为什么只有一个实例
 * markdown-it 的规则注册是有状态的（`ruler` 里插规则、`renderer.rules` 里挂函数），
 * 每渲染一次建一个实例等于每次重跑一遍装配。单例在模块加载后只装配一次。
 *
 * # 为什么不开 `html`
 * `html: false` 让库自己转义文本、不产出原始 HTML token——这正是旧渲染器
 * 「只输出自己生成的标签」的安全模型，因此 `v-html` 仍然不需要 DOMPurify。
 * 唯一的例外是 Markdown 语法本身能产出的 `<img>`，由 `image.ts` 单独白名单化。
 *
 * # env 约定
 * `render(src, { baseDir })`：`baseDir` 是当前笔记所在目录（相对笔记根目录），
 * 图片据此把相对路径换成 `readflow-asset://` URL。不传时按根目录解析。
 */

import MarkdownIt from 'markdown-it'
import { installClassContract } from './classContract'
import { calloutPlugin } from './callout'
import { flattenPlugin } from './flatten'
import { installImageRules } from './image'
import { installLinkRules } from './readflowRef'
import { taskListPlugin } from './taskList'
import { wikilinkPlugin } from './wikilink'

/** 渲染上下文（透传给渲染规则） */
export interface RenderEnv {
  /** 当前笔记所在目录，相对笔记根目录；根目录为空串。未传按根目录处理 */
  baseDir?: string
}

let instance: MarkdownIt | null = null

/**
 * 取全局渲染实例（首次调用时装配）
 *
 * @returns 已注册全部自定义规则的 markdown-it 实例
 */
function getMarkdownIt(): MarkdownIt {
  if (instance) return instance
  const md = new MarkdownIt({
    html: false,
    // 不自动识别裸链接：旧渲染器不会把 `www.x.com` 变成链接，保持一致
    linkify: false,
    // 单换行不强制换行（引用块内由 `quote.ts` 单独升级为 <br>）
    breaks: false,
    typographer: false,
  })

  wikilinkPlugin(md)
  installImageRules(md)
  installLinkRules(md)
  calloutPlugin(md)
  flattenPlugin(md)
  taskListPlugin(md)
  installClassContract(md)

  instance = md
  return md
}

/**
 * 渲染 Markdown 为 HTML
 *
 * @param src - 已剥掉 frontmatter 与整行注释的 Markdown 正文
 * @param env - 渲染上下文
 * @returns 可 `v-html` 的 HTML 字符串
 */
export function render(src: string, env: RenderEnv): string {
  return getMarkdownIt().render(src, env)
}
