/**
 * 资料的类型判定：看扩展名，不看库里的字段
 *
 * # 为什么不落库
 * 扩展名是导入那一刻的原始文件名的一部分，之后永远不会变——它就是这份资料
 * "本来是什么"的答案。存成一个字段等于把同一个事实写两遍，而重复的事实早晚
 * 会不一致（改了文件名的规则却忘了补列）。
 *
 * # 三种处理方式，不是十几个格式
 * 界面上只需要知道右栏该用哪个组件：
 * - `pdf`：应用内渲染（pdf.js），可分段抽取、可纳入研究；
 * - `image`：应用内直接贴出来看；
 * - `office`：应用内不渲染，交给系统里的软件打开。
 * 具体是哪一种格式属于"展示细节"，由 {@link docTag} 给角标文案。
 */

/** 右栏处理方式 */
export type DocKind = 'pdf' | 'image' | 'office'

/** 应用内直接显示图片的格式（不含 svg：矢量图既是图片也是可执行文档，没必要冒这个险） */
const IMAGE_EXTS = new Set(['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'])

/** 取小写扩展名（没有扩展名返回空串） */
export function docExt(fileName: string): string {
  const i = fileName.lastIndexOf('.')
  return i > 0 ? fileName.slice(i + 1).toLowerCase() : ''
}

/** 这份资料右栏怎么处理 */
export function docKind(fileName: string): DocKind {
  const ext = docExt(fileName)
  if (ext === 'pdf') return 'pdf'
  if (IMAGE_EXTS.has(ext)) return 'image'
  return 'office'
}

/** 列表行尾的类型角标（PDF / DOCX / XLSX / PNG…），无扩展名时给「文件」 */
export function docTag(fileName: string): string {
  const ext = docExt(fileName)
  return (ext || 'file').toUpperCase()
}

/** 图片的 MIME（转 blob URL 用）；未知格式退回 octet-stream */
export function imageMime(fileName: string): string {
  const ext = docExt(fileName)
  if (ext === 'jpg' || ext === 'jpeg') return 'image/jpeg'
  if (ext === 'png') return 'image/png'
  if (ext === 'webp') return 'image/webp'
  if (ext === 'gif') return 'image/gif'
  if (ext === 'bmp') return 'image/bmp'
  return 'application/octet-stream'
}

/** 字节数的可读写法（KB / MB，保留一位小数） */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / 1024 / 1024).toFixed(1)} MB`
}
