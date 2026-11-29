import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import Icons from 'unplugin-icons/vite'
import { resolve } from 'path'

export default defineConfig({
  plugins: [
    vue(),
    // 图标方案：Iconify 图标集 + 构建期本地编译。
    // `import IconX from '~icons/lucide/xxx'` 在构建时从本地安装的
    // @iconify-json/lucide 取 SVG 数据编译成内联组件，打进 dist 产物；
    // 运行时零网络请求（区别于 @iconify/vue 的按需 API 加载）。
    Icons({ compiler: 'vue3' }),
  ],
  resolve: {
    alias: {
      '@': resolve(__dirname, 'src'),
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
