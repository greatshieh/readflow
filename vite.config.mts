import { defineConfig, type Plugin, type ViteDevServer } from 'vite'
import vue from '@vitejs/plugin-vue'
import Icons from 'unplugin-icons/vite'
import { resolve, sep } from 'path'
import { createReadStream, existsSync, statSync, cpSync } from 'node:fs'

/**
 * pdf.js 的配套资源：编码表、标准字体、图像解码器、色彩配置
 *
 * # 为什么需要
 * 不少中文 PDF 的文字编码是预定义 CMap（如 `ETen-B5-H`），pdf.js 解码时要去取
 * cmap 文件，取不到就整段画不出来（日志只有一句
 * "Ensure that the `cMapUrl` API parameter is provided"）。
 *
 * # 为什么不放进 public/
 * 这些文件随 pdfjs-dist 版本走，放在 public/ 要么把二进制提交进仓库，要么靠脚本
 * 在开发 / 构建前手工同步。这里让开发服务器和构建产物都直接从 node_modules 取，
 * 版本永远与代码里 import 的 pdf.js 一致。
 *
 * # 两件事
 * - 开发：`/pdfjs-assets/<目录>/...` 映射到 node_modules/pdfjs-dist 下同名目录；
 * - 构建：把这四个目录复制到 `<outDir>/pdfjs-assets/`。
 * 运行时的路径在 `src/utils/pdf.ts` 里按应用自身地址拼出（见 `openPdf`）。
 */
const PDFJS_PACKAGE_DIR = resolve(import.meta.dirname, 'node_modules/pdfjs-dist')
/** 产物内的相对路径（与 `src/utils/pdf.ts` 的 ASSET_BASE 保持一致） */
const PDFJS_ASSET_PREFIX = '/pdfjs-assets/'
/** 需要带上的目录；cmaps 是文字解码的刚需，其余三项管字体替换、JPEG2000 / JBIG2 图像与色彩 */
const PDFJS_ASSET_DIRS = ['cmaps', 'standard_fonts', 'wasm', 'iccs'] as const
const MIME: Record<string, string> = {
  '.wasm': 'application/wasm',
  '.bcmap': 'application/octet-stream',
  '.pfb': 'application/octet-stream',
  '.ttf': 'font/ttf',
  '.icc': 'application/octet-stream',
}

/** 开发服务器：把 /pdfjs-assets/... 指到 node_modules 里的真实文件 */
function servePdfjsAssets(server: ViteDevServer): void {
  server.middlewares.use((req, res, next) => {
    const url = (req.url ?? '').split('?')[0]
    if (!url.startsWith(PDFJS_ASSET_PREFIX)) return next()
    const decoded = decodeURIComponent(url.slice(PDFJS_ASSET_PREFIX.length))
    const [top, ...rest] = decoded.split('/')
    if (!(PDFJS_ASSET_DIRS as readonly string[]).includes(top) || rest.some((s) => !s || s === '.' || s === '..')) {
      res.statusCode = 404
      res.end('not found')
      return
    }
    const file = resolve(PDFJS_PACKAGE_DIR, decoded)
    if (!file.startsWith(PDFJS_PACKAGE_DIR + sep) || !existsSync(file) || !statSync(file).isFile()) {
      res.statusCode = 404
      res.end('not found')
      return
    }
    res.statusCode = 200
    res.setHeader('Content-Type', MIME[file.slice(file.lastIndexOf('.'))] ?? 'application/octet-stream')
    res.setHeader('Cache-Control', 'no-cache')
    createReadStream(file).pipe(res)
  })
}

/** 构建：把资源目录复制进产物（outDir 会在每次构建前清空，所以必须在写包之后做） */
function copyPdfjsAssetsToDist(): void {
  // outDir 在下方 build.outDir 里声明，这里必须保持一致
  const target = resolve(import.meta.dirname, 'dist', PDFJS_ASSET_PREFIX.slice(1))
  for (const dir of PDFJS_ASSET_DIRS) {
    cpSync(resolve(PDFJS_PACKAGE_DIR, dir), resolve(target, dir), { recursive: true })
  }
}

function pdfjsAssets(): Plugin {
  return {
    name: 'readflow:pdfjs-assets',
    configureServer: servePdfjsAssets,
    closeBundle: copyPdfjsAssetsToDist,
  }
}

export default defineConfig({
  plugins: [
    vue(),
    // 图标方案：Iconify 图标集 + 构建期本地编译。
    // `import IconX from '~icons/lucide/xxx'` 在构建时从本地安装的
    // @iconify-json/lucide 取 SVG 数据编译成内联组件，打进 dist 产物；
    // 运行时零网络请求（区别于 @iconify/vue 的按需 API 加载）。
    Icons({ compiler: 'vue3' }),
    pdfjsAssets(),
  ],
  resolve: {
    alias: {
      '@': resolve(import.meta.dirname, 'src'),
    },
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: 'esnext',
    minify: false,
    outDir: 'dist',
  },
})
