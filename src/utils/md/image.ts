/**
 * 图片：`![](相对路径)` 与 Obsidian 嵌入语法 `![[图片.png]]`
 *
 * # 为什么图片要单独一条渲染规则
 * `html: false` 只挡原始 HTML，**挡不住 Markdown 语法产生的 `<img>`**。若不接管，
 * `![](../../.ssh/id_rsa)` 就是一个读本地文件的入口。所以 `src` 必须在这里过一遍
 * 白名单（`assetUrl.ts`），只接受「笔记根目录内的相对路径」与 `http(s)` 外链。
 *
 * # 为什么还要支持 `![[...]]`
 * 笔记目录是给 Obsidian 用的，用户粘贴截图时 `![[Pasted image.png]]` 是最常见的写法。
 * 只认 `![]()` 等于让一半的既有笔记显示成裸文本。
 */

import type MarkdownIt from 'markdown-it'
import type { RendererRule, StateInline } from 'markdown-it'
import { escapeHtml } from './escape'
import { isImagePath, resolveImageSrc } from './assetUrl'
import type { RenderEnv } from './index'

/**
 * 取渲染上下文里的笔记目录
 *
 * @param env - markdown-it 透传的 env
 * @returns 相对目录；未传时为空串（按笔记根目录解析）
 */
function baseDirOf(env: unknown): string {
  return (env as RenderEnv | undefined)?.baseDir ?? ''
}

/** `![[...]]` 的起始字符码 */
const BANG = 0x21
const OPEN = 0x5b

/**
 * 匹配 Obsidian 嵌入语法 `![[文件名]]`
 *
 * 只接受图片扩展名：`![[另一篇笔记]]` 是"嵌入笔记"，本应用不做那件事，
 * 让它退回普通文本（前面的 `!` 与后面的双链 chip 各归各位）比渲染成裂图好。
 */
function embedRule(state: StateInline, silent: boolean): boolean {
  const src = state.src
  const start = state.pos
  if (src.charCodeAt(start) !== BANG) return false
  if (src.charCodeAt(start + 1) !== OPEN || src.charCodeAt(start + 2) !== OPEN) return false
  const end = src.indexOf(']]', start + 3)
  if (end < 0) return false
  const inner = src.slice(start + 3, end)
  if (!inner || /[\n|[\]!]/.test(inner)) return false
  if (!isImagePath(inner.trim())) return false

  if (!silent) {
    const token = state.push('embed', '', 0)
    token.meta = { target: inner.trim() }
  }
  state.pos = end + 2
  return true
}

/**
 * 注册图片规则
 *
 * @param md - markdown-it 实例
 */
export function installImageRules(md: MarkdownIt): void {
  const image: RendererRule = (tokens, idx, _options, env) => {
    const token = tokens[idx]
    const src = token.attrGet('src') ?? ''
    const alt = token.content || ''
    const url = resolveImageSrc(src, baseDirOf(env))
    // 降级：把 alt（没有 alt 就用路径）当文字显示。留一行可见的痕迹，
    // 比一个静默的空段落更容易让人发现"这张图没加载出来"
    if (!url) return escapeHtml(alt || src)
    const title = token.attrGet('title')
    const tip = title ? ` title="${escapeHtml(title)}"` : ''
    return `<img class="md-img" src="${escapeHtml(url)}" alt="${escapeHtml(alt)}" loading="lazy"${tip}>`
  }

  const embed: RendererRule = (tokens, idx, _options, env) => {
    const target = (tokens[idx].meta as { target: string }).target
    const url = resolveImageSrc(target, baseDirOf(env))
    if (!url) return escapeHtml(target)
    return `<img class="md-img" src="${escapeHtml(url)}" alt="${escapeHtml(target)}" loading="lazy">`
  }

  md.inline.ruler.before('image', 'readflow_embed', embedRule)
  md.renderer.rules.image = image
  md.renderer.rules.embed = embed
}
