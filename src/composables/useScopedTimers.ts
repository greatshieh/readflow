/**
 * 组件作用域内的定时器登记
 *
 * # 职责
 * 统一登记 `setTimeout` 句柄，并在组件卸载时一次性清空。
 *
 * # 为什么需要
 * 复制反馈、搜索防抖这类"延时复位"散落在组件里时，最容易漏掉的是**卸载清理**：
 * 组件销毁后定时器仍会到期，回调于是向已卸载的组件写状态（或补发一次后端请求）。
 * 此前 ContentToolbar 与 ArticleColumn 各写了一份完全相同的
 * 「数组 + schedule + onUnmounted 清空」，漏改一处就是一处泄漏。
 *
 * # 用法
 * 只能在 `setup` 顶层调用（内部依赖 `onUnmounted`）：
 * ```ts
 * const { schedule } = useScopedTimers()
 * schedule(() => (copied.value = false), 1500)
 * ```
 */

import { onUnmounted } from 'vue'

/** 定时器句柄类型（浏览器与 Node 环境下 `setTimeout` 返回类型不同，取环境推断值） */
type TimerId = ReturnType<typeof setTimeout>

/**
 * 创建一组随组件生命周期自动清理的定时器
 *
 * @returns `schedule`：登记延时回调并返回句柄（需要提前取消时交给 `clearTimeout`）
 */
export function useScopedTimers(): {
  schedule: (fn: () => void, delay: number) => TimerId
} {
  const timers: TimerId[] = []

  /**
   * 登记一个延时回调并返回句柄
   *
   * @param fn - 到期执行的回调
   * @param delay - 延迟毫秒数
   * @returns 定时器句柄
   */
  function schedule(fn: () => void, delay: number): TimerId {
    const id = setTimeout(fn, delay)
    timers.push(id)
    return id
  }

  onUnmounted(() => {
    timers.forEach(clearTimeout)
    timers.length = 0
  })

  return { schedule }
}
