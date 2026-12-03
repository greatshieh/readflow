/**
 * pdf.js 惰性加载器
 *
 * # 为什么惰性
 * pdf.js 主模块 + worker 约 1MB（gzip 后 300KB+），而在资料库里打开 PDF 不是应用的第一落点。
 * 动态 import 让它独立成异步 chunk，首屏加载完全不碰它；首次打开 PDF / 首次
 * 导入 PDF 时才拉起，之后进程内缓存同一份实例。
 *
 * # worker 的接法
 * pdf.js 默认在主线程跑 worker 代码（假 worker），大文件渲染会卡 UI。
 * 这里把 worker 以独立资产 URL 交给 `GlobalWorkerOptions`：Vite 的 `?url` 导入
 * 在构建期把 worker 文件复制进产物并给出带 hash 的路径，运行时零网络请求
 * （与应用其余部分同源），真 worker 线程渲染。
 *
 * # 谁在用
 * - `stores/documents.ts`：导入后抽取全文（getTextContent）建索引；
 * - `components/notes/PdfViewer.vue`：渲染页面（canvas + 文本层）。
 * 两处都通过 `openPdf` 打开，共用同一份加载保证 worker 只初始化一次、
 * 配套资源的路径也只在这一处声明。
 */

import type { PDFDocumentLoadingTask } from 'pdfjs-dist'

/** 配套资源在产物里的相对路径（与 vite.config.mts 的 PDFJS_ASSET_PREFIX 保持一致） */
const ASSET_BASE = 'pdfjs-assets/'

/** 取某个资源目录的完整地址：按应用自身地址解析，开发与打包后都成立 */
function assetUrl(dir: 'cmaps' | 'standard_fonts' | 'wasm' | 'iccs'): string {
  return new URL(`${ASSET_BASE}${dir}/`, document.baseURI).href
}

let instance: Promise<typeof import('pdfjs-dist')> | null = null

/** 取共享的 pdf.js 实例（首次调用时加载模块并挂 worker） */
export function loadPdfJs(): Promise<typeof import('pdfjs-dist')> {
  if (!instance) {
    instance = (async () => {
      const pdfjs = await import('pdfjs-dist')
      const workerUrl = (await import('pdfjs-dist/build/pdf.worker.min.mjs?url')).default
      pdfjs.GlobalWorkerOptions.workerSrc = workerUrl
      return pdfjs
    })()
  }
  return instance
}

/**
 * 打开一份 PDF（渲染与抽文本的唯一入口）
 *
 * 除了字节，还要告诉 pdf.js 去哪里取配套资源，缺了会静默丢内容：
 * - `cMapUrl`：预定义 CMap（`ETen-B5-H` 这类港台繁体编码）的解码表。
 *   不少中文 PDF 的字体虽然内嵌，文字编码却依赖它，取不到整段画不出来，
 *   抽出的文本也是缺字的。`cMapPacked` 表示用压缩后的 `.bcmap`；
 * - `standardFontDataUrl`：PDF 里没内嵌的 14 种标准字体的替代实现；
 * - `wasmUrl`：JPEG2000 / JBIG2 图像与色彩管理的解码器；
 * - `iccUrl`：色彩特性文件。
 * 这些文件在 Vite 里从 pdfjs-dist 映射 / 复制过来，见 vite.config.mts。
 */
export async function openPdf(data: Uint8Array | ArrayBuffer): Promise<PDFDocumentLoadingTask> {
  const pdfjs = await loadPdfJs()
  return pdfjs.getDocument({
    data,
    cMapUrl: assetUrl('cmaps'),
    cMapPacked: true,
    standardFontDataUrl: assetUrl('standard_fonts'),
    wasmUrl: assetUrl('wasm'),
    iccUrl: assetUrl('iccs'),
  })
}
