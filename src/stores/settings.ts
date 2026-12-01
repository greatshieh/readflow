/**
 * 应用设置 Store（Pinia）
 *
 * # 职责
 * 管理 ReadFlow 的全局配置项（AI 模型配置、主题偏好等），是前端读写"设置"的**唯一入口**。
 * 对外暴露 `useSettingsStore()`，消费方可拿到 `settings` 列表与
 * `loadSettings` / `setSetting` / `getSetting` 三个操作。
 *
 * # 设计意图
 * - **数据落库在 Rust 侧**：本 store 自身不做任何持久化，所有读写都通过
 *   `invoke()` 交给 Rust 后端（对应 `db.rs` 中 `settings` 表的 key-value 结构，
 *   值统一为字符串，复杂配置由调用方自行 JSON 序列化后存入）。
 *   这正是"前端只做展示 + 必要数据处理"这一核心架构规则的体现。
 * - **内存缓存优先**：`settings` 在 `loadSettings()` 后被完整缓存到内存，
 *   `getSetting()` 直接从缓存读取，避免每次渲染都穿透到后端。
 * - **写后同步**：`setSetting()` 采取"先落库成功、再更新本地缓存"的顺序，
 *   保证内存与数据库不会出现"本地显示已保存但后端失败"的假成功状态。
 *
 * # 使用方
 * 设置面板（AI 提供商配置、主题切换等需要持久化偏好的界面）。
 *
 * # 注意事项
 * - Tauri invoke 参数约定：前端一律传 **camelCase**（如 `feedId`、`articleId`），
 *   Rust 端用 snake_case 接收，Tauri 自动完成转换。本文件的 `key` / `value`
 *   为单词名无需转换，但若后续新增多词参数，务必保持 camelCase。
 * - 与 `feeds.ts` / `articles.ts` 不同，本文件是**静态** `import { invoke }`，
 *   因此没有浏览器预览模式的 mock 回退：`npm run dev` 下调用本 store 会直接抛错。
 *   真实 Tauri 桌面应用中不存在该问题（内建环境检测见 `@tauri-apps/api/core`）。
 */

import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
// `@/types` 导出的是单数形式的 `Setting`（对应 settings 表中的一行 key-value 记录），
// 因此 `settings` 列表的类型为 `Setting[]`
import type { Setting } from '@/types'

export const useSettingsStore = defineStore('settings', () => {
  /** 全量设置项缓存（key-value 列表，与 Rust 侧 settings 表一一对应） */
  const settings = ref<Setting[]>([])

  /* ── 写入状态（2026-12-01 设置面板改为即改即存后新增）────────────────────
     设置面板不再有「保存」按钮，每次控件变更都直接落库。这类写入是单行 upsert，
     用户感知不到延迟，但需要两个可见信号：
     - `pendingWrites`：在途写入数。底栏据此显示"保存中…"，
       并防止"连点三个开关，最后一个失败却报成功"这种错觉。
     - `lastError`：最近一次写入的失败原因。失败时不弹窗打断（连续改设置时
       弹窗会连成一片），由底栏红字统一承载。
     - `lastSavedAt`：最近一次成功写入的时间戳，底栏据此显示"已保存"，
       下次修改前一直保留（比"提示 2 秒后消失"更稳：设置页往往一边改一边看效果）。 */
  const pendingWrites = ref(0)
  const lastError = ref('')
  const lastSavedAt = ref(0)

  /**
   * 从 Rust 后端加载全部设置项并覆盖本地缓存
   *
   * 采用"整体覆盖"而非"增量合并"，原因：设置项数量很小（几十条以内），
   * 全量拉取的成本远低于维护增量同步逻辑带来的复杂度与不一致风险。
   *
   * @returns 无返回值，结果直接写入 store 的 `settings`
   * @throws 后端 `settings_get_all` 命令失败时，Promise 会 reject（本函数不吞异常，
   *         由调用方决定是否提示用户）；失败时 `settings` 保持调用前的旧值
   */
  async function loadSettings() {
    settings.value = await invoke<Setting[]>('settings_get_all')
  }

  /**
   * 写入单个设置项（先落库，成功后同步本地缓存）
   *
   * 先 await 后端写入再改内存，是为了避免"后端失败但前端显示已保存"的假成功；
   * 更新缓存而非重新拉取全量，是为了让设置面板的连续修改保持低延迟。
   *
   * 本函数同时维护写入状态（pendingWrites / lastError / lastSavedAt）：
   * 设置面板的所有控件都走这里，状态因此自动一致，调用方无需各自计数。
   *
   * @param key - 设置键（如 `ai_openai_url`、`theme`），与 Rust 侧主键一致
   * @param value - 设置值（原始字符串；复杂结构请调用方先 `JSON.stringify`）
   * @returns 实际落库的值。多数情况等于 `value`，但后端会归一化个别键
   *          （`proxy_url` 会补全协议前缀），缓存按返回值写才不会与库不一致
   * @throws 后端 `settings_set` 命令失败时 reject，此时本地缓存不会被修改
   */
  async function setSetting(key: string, value: string): Promise<string> {
    pendingWrites.value++
    try {
      // 参数名 key / value 与 Rust 端 snake_case 形参同名，无需 camelCase 转换
      const stored = await invoke<string>('settings_set', { key, value })
      const setting = settings.value.find(s => s.key === key)
      if (setting) {
        setting.value = stored
      } else {
        // 新增项：后端已写入成功，这里补进缓存以免下次渲染取不到
        settings.value.push({ key, value: stored })
      }
      lastError.value = ''
      lastSavedAt.value = Date.now()
      return stored
    } catch (e) {
      // Tauri 的 invoke 失败时 reject 的是后端返回的**字符串**而非 Error，
      // 直接取 message 会把真正原因（"不支持的代理协议 ftp"）丢成空串
      lastError.value = e instanceof Error ? e.message : String(e ?? '') || `写入「${key}」失败`
      throw e
    } finally {
      pendingWrites.value--
    }
  }

  /**
   * 清空写入状态（设置面板每次打开时调用）
   *
   * 上一次会话留下的"已保存 / 保存失败"不该出现在新一次打开的底栏里。
   *
   * @returns 无返回值
   */
  function resetSyncState() {
    lastError.value = ''
    lastSavedAt.value = 0
  }

  /**
   * 从本地缓存读取单个设置项（同步、不触网、不触后端）
   *
   * 设计为同步读取是因为它常被模板/计算属性高频调用；调用前请确保
   * 至少执行过一次 `loadSettings()`，否则会拿到 undefined。
   *
   * @param key - 设置键
   * @returns 对应的设置值；缓存未命中（键不存在或尚未加载）时返回 `undefined`
   */
  function getSetting(key: string): string | undefined {
    return settings.value.find(s => s.key === key)?.value
  }

  return {
    settings,
    pendingWrites,
    lastError,
    lastSavedAt,
    loadSettings,
    setSetting,
    getSetting,
    resetSyncState,
  }
})

// 开发期热更新：用新定义重建 Pinia 实例。
// 少了这段，Vite 热更新只重跑本模块，而 pinia 缓存里仍是旧实例的 action 集合，
// 于是新组件调用本轮新增的方法会拿到 undefined，TypeError 被事件处理器吞掉，
// 界面表现是「点了没反应」；生产构建不会进入本分支。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useSettingsStore, import.meta.hot))
}
