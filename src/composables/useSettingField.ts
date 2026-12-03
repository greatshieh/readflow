/**
 * 设置字段绑定（composable）
 *
 * # 职责
 * 把「settings 表里的一个键」包装成可以直接 v-model 的字段，写入即落库。
 * 设置面板在 2026-12-01 改为「即改即存」后，六个 tab 里的每个控件都通过这里
 * 绑定，不再各自维护 `ref` + 打开时回填 + 底部保存时批量提交。
 *
 * # 为什么值得单独抽一层
 * 旧模型（本地 ref + 一次性 save）有三个结构性问题：
 * 1. **切 tab 静默丢改动**：各 tab 用 v-if 挂载，切走即销毁，未保存的修改蒸发；
 * 2. **回填逻辑重复五遍**：每个字段都要在 `watch(open)` 里写一遍"从 store 读、缺省给什么"；
 * 3. **保存是"全量覆盖"**：一次 save 会把所有字段重写一遍，某个字段被别处改过也会被覆盖回去。
 * 即改即存 + 单键写入同时消掉这三点：真值只有一份（后端），控件只是它的视图。
 *
 * # 失败如何处理
 * 写入失败不弹窗、不回滚本地值——store 会把原因记进 `lastError`，由设置面板底栏
 * 统一显示红字。连续调三个开关时弹三次窗比"有一条红字"更糟；而本地值不回滚
 * 是因为 `get()` 始终读 store 缓存，写入没成功缓存就没变，下一次渲染自然回到旧值。
 *
 * # 使用约束
 * 必须在组件 setup 内调用（内部用到 `onUnmounted` 与 `watch`）。
 */

import { computed, onUnmounted, ref, watch } from 'vue'
import { useSettingsStore } from '@/stores/settings'

/**
 * 枚举型字段（下拉 / 分段控件 / 主题预览）
 *
 * 读取：store 缓存值，缺省回落 `fallback`。
 * 写入：立即落库；同一值不重复写（避免连点产生无意义的 IPC）。
 *
 * @param key - settings 表主键
 * @param fallback - 键缺失时的缺省值（与 Rust 侧判据保持一致）
 * @returns 可直接 v-model 的只读计算属性
 */
export function useSettingChoice(key: string, fallback = '') {
  const store = useSettingsStore()
  return computed<string>({
    get: () => store.getSetting(key) ?? fallback,
    set: (value) => {
      if (value === (store.getSetting(key) ?? fallback)) return
      // 错误已由 store 记入 lastError（底栏展示），这里只防止 unhandled rejection
      void store.setSetting(key, value).catch(() => {})
    },
  })
}

/**
 * 开关型字段（AppSwitch）
 *
 * 落库格式固定为 "1" / "0"。缺省方向由 `defaultOn` 决定：
 * - 通知类开关缺省开启（Rust 侧判据是"只认显式的 0"）→ `defaultOn = true`
 * - 译文导出缺省关闭 → `defaultOn = false`
 *
 * @param key - settings 表主键
 * @param defaultOn - 键缺失时视为开还是关
 * @returns 可直接 v-model 的布尔计算属性
 */
export function useSettingFlag(key: string, defaultOn = true) {
  const store = useSettingsStore()
  return computed<boolean>({
    get: () => {
      const raw = store.getSetting(key)
      return raw === undefined ? defaultOn : raw !== '0'
    },
    set: (on: boolean) => {
      void store.setSetting(key, on ? '1' : '0').catch(() => {})
    },
  })
}

/** 文本字段的可选行为 */
interface TextFieldOptions {
  /**
   * 停止输入多久后写库（毫秒）
   *
   * 默认 500ms：足够覆盖一整句 URL 的输入节奏，也不会让"改完就走"的场景丢改动
   * （离开页面/组件卸载时会强制 flush）。
   */
  debounce?: number
  /**
   * 写入前的归一化（默认 trim）
   *
   * RSSHub 地址要额外去尾部斜杠，导出目录要"留空回落默认值"——这些规则原先散在
   * 各 tab 的 save 函数里，现在收进字段定义，避免"某个入口忘了归一化"。
   */
  normalize?: (value: string) => string
  /**
   * 只在失焦 / 卸载时提交，不随输入防抖写库
   *
   * 用于两类字段：
   * - 后端会校验的（代理地址）：写到一半的 "http://1" 会被后端判为非法协议，
   *   每敲几个字就在底栏报一次错，比不提示还糟；
   * - 密钥类（API Key）：中间态没有落库价值，反而在库里留下一串半截密钥。
   */
  lazy?: boolean
}

/**
 * 文本字段句柄
 *
 * `value` 是**字符串本身**，不是 Ref——模板里直接写 `v-model="field.value"`。
 * 读走 getter、写走 setter，两侧都代理到内部那只 ref 上。
 */
export interface SettingTextField {
  /** 输入框当前文本（可直接 v-model） */
  value: string
  /** 取消防抖并立即写库（blur / 卸载时调用） */
  flush: () => void
}

/**
 * 文本型字段（输入框）
 *
 * 与枚举型不同，文本每敲一个字就落库会写出几百条中间态（"h"、"ht"、"htt"…），
 * 因此走「停止输入 debounce 后写」，并在 blur / 组件卸载时强制 flush。
 *
 * 后端可能归一化输入（例如代理地址补 `http://`）。归一化结果只在用户已停止输入
 * 时回填输入框，否则会把正在敲的半截地址替换掉。
 *
 * # 为什么返回访问器对象而不是 `{ value: ref }`
 * 调用方在模板里写的是 `v-model="field.value"`。若直接返回装载 ref 的普通对象，
 * 模板读到的是**Ref 对象本身**（`<script setup>` 只对顶层 ref 做自动解包，普通对象
 * 的属性不在此列），于是 `<input>` 被赋成 `[object Object]`，输入也不会经 ref 的
 * watch 落库。访问器把 `.value` 的读写都转给内部 ref，这一层差异对模板完全透明。
 *
 * @param key - settings 表主键
 * @param fallback - 键缺失时的缺省值
 * @param options - debounce 时长与归一化函数
 * @returns `value` 为可 v-model 的本地副本；`flush` 供 blur / 显式提交调用
 */
export function useSettingText(
  key: string,
  fallback = '',
  options: TextFieldOptions = {}
): SettingTextField {
  const store = useSettingsStore()
  const normalize = options.normalize ?? ((v: string) => v.trim())
  const delay = options.debounce ?? 500

  /** 输入框的本地副本（真值；模板经下方访问器读写） */
  const value = ref(store.getSetting(key) ?? fallback)
  /** 最近一次成功落库的值（用于"值没变就不写"与回环判断） */
  let lastWritten = normalize(value.value)
  /** 最近一次用户输入的时间戳（决定能否安全回填归一化结果） */
  let lastInputAt = 0
  /** 在途 debounce 句柄 */
  let timer: ReturnType<typeof setTimeout> | null = null

  /**
   * 立即写库
   *
   * @returns 无返回值；失败由 store 记录
   */
  async function write(): Promise<void> {
    const next = normalize(value.value)
    if (next === lastWritten) return
    try {
      const stored = await store.setSetting(key, next)
      lastWritten = stored
      // 仅在用户已停止输入时回填后端归一化结果（例如补全的 http:// 前缀）。
      // 600ms 的判断窗口略大于 debounce：刚写完库的一瞬间用户常常已经继续敲字了。
      if (Date.now() - lastInputAt > 600 && normalize(value.value) === next) {
        value.value = stored
      }
    } catch {
      // 保持本地输入不清空：用户还要改，清掉只会让他重打一遍
    }
  }

  /**
   * 取消防抖并立即写库（blur / 卸载 / 显式提交时调用）
   *
   * @returns 无返回值
   */
  function flush(): void {
    if (timer) {
      clearTimeout(timer)
      timer = null
    }
    void write()
  }

  // 输入 → 防抖写库（lazy 模式下不排定时器，只在 flush 时写）
  watch(value, () => {
    lastInputAt = Date.now()
    if (options.lazy) return
    if (timer) clearTimeout(timer)
    timer = setTimeout(() => {
      timer = null
      void write()
    }, delay)
  })

  // 外部改动（别处写入同一键、恢复备份后重载）→ 同步回输入框。
  // 只在没有在途输入时同步，否则会打断正在输入的内容。
  watch(
    () => store.getSetting(key),
    (next) => {
      if (next === undefined || next === lastWritten || timer) return
      lastWritten = next
      value.value = next
    }
  )

  onUnmounted(flush)

  return {
    // 读写都代理到内部 ref：模板拿到的是字符串，赋值仍会触发上面那条 watch
    get value() {
      return value.value
    },
    set value(next: string) {
      value.value = next
    },
    flush,
  }
}
