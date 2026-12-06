/**
 * 笔记附件的 URL 解析
 *
 * # 为什么需要一层转换
 * WebView 把 `![](附件/a.png)` 里的相对路径解析到应用自身的 origin
 * （`tauri://localhost/` 或 `http://tauri.localhost/`），那里没有笔记目录里的文件。
 * 因此渲染时必须把「相对笔记的路径」换成自定义协议 URL，由 Rust 侧读盘返回。
 *
 * # 为什么不用 tauri 的 assetProtocol
 * `assetProtocol` 的 scope 是**静态配置**，而笔记根目录是用户在运行时选的：
 * 要么每次切目录都动态增删 scope（漏一步就是一片裂图），要么开一个宽 scope
 * （等于把整块盘交给 WebView）。自定义协议在 Rust 侧一处校验，切目录零维护。
 *
 * # 安全边界
 * 这里只做「拼路径」，真正的边界在 Rust 侧（`asset.rs`）：路径必须在笔记根目录内、
 * 只读、扩展名白名单。前端被绕过也读不到别的文件。
 */

/** 自定义协议前缀：`readflow-asset://local/<相对笔记根目录的路径>` */
const ASSET_PREFIX = 'readflow-asset://local/'

/** 允许在正文里显示的图片扩展名（与 `src-tauri/src/asset.rs` 的白名单保持一致） */
const IMAGE_EXTS = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg'])

/**
 * 取扩展名（小写，不含点）
 *
 * @param path - 文件路径或 URL
 * @returns 扩展名；没有则空串
 */
function extOf(path: string): string {
  const clean = path.split(/[?#]/)[0]
  const slash = clean.lastIndexOf('/')
  const dot = clean.lastIndexOf('.')
  return dot > slash ? clean.slice(dot + 1).toLowerCase() : ''
}

/**
 * 是否是可显示的图片
 *
 * @param path - 文件路径
 * @returns 扩展名在白名单内
 */
export function isImagePath(path: string): boolean {
  return IMAGE_EXTS.has(extOf(path))
}

/**
 * 把 `base` 与 `rel` 拼起来并消掉 `.` / `..`
 *
 * 越出根目录（`..` 多于已有层级）时返回 null。**这一步不能省**：即便 Rust 侧
 * 还会再校验一次，前端也不该把 `../../../etc/passwd` 这种 URL 发出去。
 *
 * @param base - 当前笔记所在目录（相对笔记根目录，`/` 分隔，根目录为空串）
 * @param rel - 图片引用里的路径
 * @returns 归一化后的相对路径；越界返回 null
 */
function joinRelative(base: string, rel: string): string | null {
  const segs: string[] = []
  for (const part of `${base}/${rel}`.split('/')) {
    if (part === '' || part === '.') continue
    if (part === '..') {
      if (segs.length === 0) return null
      segs.pop()
      continue
    }
    segs.push(part)
  }
  return segs.length > 0 ? segs.join('/') : null
}

/**
 * 逐段百分号编码
 *
 * 不能用 `encodeURI`：它不转义 `#` 与 `?`，文件名里带这两个字符就会被截断。
 * 逐段 `encodeURIComponent` 后再用 `/` 拼回去，斜杠作为分隔符保留。
 *
 * @param rel - `/` 分隔的相对路径
 * @returns 编码后的路径
 */
function encodePath(rel: string): string {
  return rel.split('/').map(encodeURIComponent).join('/')
}

/**
 * 尽力解码百分号转义
 *
 * markdown-it 在产出 `image` token 前已经对 `src` 做过一次 `encodeURI` 式的
 * 规范化（`![图](附件/a.png)` 到渲染阶段已经是 `%E9%99%84%E4%BB%B6/a.png`）。
 * 不先解回来就再编码一次，中文路径会变成 `%25E9%2599...` 的双重转义。
 *
 * 解不开（用户手写了非法的 `%` 序列）就按原样用，不抛错。
 *
 * @param s - 可能已被编码的路径
 * @returns 解码后的路径
 */
function decodeOnce(s: string): string {
  try {
    return decodeURIComponent(s)
  } catch {
    return s
  }
}

/**
 * 图片 `src` → 可直接放进 `<img>` 的 URL
 *
 * @param src - Markdown 里的原始 `src`
 * @param baseDir - 当前笔记所在目录（相对笔记根目录）
 * @returns 可用 URL；不允许时返回 null（调用方降级为纯文本）
 */
export function resolveImageSrc(src: string, baseDir: string): string | null {
  const raw = src.trim()
  if (!raw) return null
  // 已经是本协议（重复渲染 / 用户手写）：原样放行，不再拼一次
  if (raw.startsWith(ASSET_PREFIX)) return raw
  // 外链图片直连。不做离线缓存：拉不到就是裂图，比"悄悄存一份"更可预期。
  // 外链保持 markdown-it 规范化后的形态，不再解码——URL 里的 `%20` 就是编码后的空格
  if (/^https?:\/\//i.test(raw)) return raw
  // 其余带协议的（data: / file: / javascript: ...）一律拒绝
  if (/^[a-z][a-z0-9+.-]*:/i.test(raw)) return null
  // 绝对路径（含 Windows 盘符）不接受：笔记里引用图片只认相对路径
  if (raw.startsWith('/') || raw.startsWith('\\')) return null
  const path = decodeOnce(raw).replace(/\\/g, '/')
  if (!isImagePath(path)) return null
  const rel = joinRelative(baseDir, path)
  return rel ? ASSET_PREFIX + encodePath(rel) : null
}
