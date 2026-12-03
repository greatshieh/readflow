/**
 * 应用级右键菜单状态（唯一实例）
 *
 * # 为什么需要一个中央 store
 * 此前只有订阅源行拦了原生右键，其余区域的事件一路冒到 WebView，露出
 * 「后退 / 前进 / 重新加载 / 检查元素」这套浏览器菜单。这不是样式问题，
 * 而是**没有应用级接管点**。接管必须满足三条：
 *
 * 1. 一处拦截：`App.vue` 在 document 上统一 `preventDefault`，从根上掐掉原生菜单；
 * 2. 一个宿主：全应用只渲染一个菜单实例（`ContextMenuHost`），否则 z-index、
 *    关闭策略、键盘导航会有两份实现，改一处漏一处；
 * 3. 一个例外：输入框 / 可编辑区保留等价的编辑菜单——一刀切禁掉右键，
 *    用户在输入框里就没法右键粘贴，那是过度设计最常见的样子。
 *
 * # 为什么菜单项由调用方构造
 * 「文章」「事件」「论点」各自认识自己的数据，中央层不该 import 五个 store 去拼菜单。
 * 这里只负责**收下 items + actions、渲染、分发**；谁能弹什么由区域自己决定，
 * 菜单的视觉与关闭策略由宿主统一。
 */
import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'
import { showAlert } from '@/stores/modal'
import type { ContextMenuItem } from '@/components/ContextMenu.vue'
import { CTX_ICONS } from '@/utils/ctxIcons'

/** 菜单出现的区域（用于调试与埋点，不参与渲染分支） */
export type CtxScope = 'article' | 'content' | 'feed' | 'event' | 'entity' | 'thesis' | 'editable'

/** 一次弹出所需的全部数据 */
export interface CtxOpenOptions {
  /** 出现的区域 */
  scope: CtxScope
  /** 视口坐标（鼠标事件的 clientX / clientY） */
  x: number
  /** 视口坐标（鼠标事件的 clientX / clientY） */
  y: number
  /** 菜单项（含分隔线） */
  items: ContextMenuItem[]
  /** key → 动作；缺 key 的项点了不会有反应（构造菜单时必须一一对应） */
  actions: Record<string, () => void | Promise<void>>
  /**
   * 菜单关闭后要归还焦点的元素
   *
   * 只有键盘打开的菜单才还焦点：鼠标用户点了别处时若也抢焦点，
   * 焦点会被硬拽回原来那一行，后续键盘操作落在意料之外的位置。
   */
  anchor?: HTMLElement | null
  /** 是否由键盘（Shift+F10 / 菜单键）触发 */
  viaKeyboard?: boolean
}

/** 当前打开的菜单；null 表示未打开 */
export interface CtxMenuState extends CtxOpenOptions {}

/**
 * 判断事件目标是否为「应当保留编辑菜单」的输入元素
 *
 * 只认文本类输入：`checkbox` / `radio` / `file` 上弹剪切粘贴本身就是无意义项，
 * 按普通区域吞掉原生菜单更干净。
 *
 * @param target - 事件目标
 * @returns 需要提供编辑菜单时返回 true
 */
export function isEditableTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  if (!el || !el.tagName) return false
  if (el.isContentEditable) return true
  const tag = el.tagName
  if (tag === 'TEXTAREA') return true
  if (tag !== 'INPUT') return false
  const type = (el as HTMLInputElement).type
  return ['text', 'search', 'url', 'email', 'password', 'tel', 'number'].includes(type)
}

/**
 * 取输入元素里的选区文本
 *
 * @param el - 输入框 / 文本域 / 可编辑区
 * @returns 选中的文本；无选区时为空串
 */
function selectedTextOf(el: HTMLElement): string {
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
    const { selectionStart: s, selectionEnd: e } = el
    if (s === null || e === null || s === e) return ''
    return el.value.slice(s, e)
  }
  return window.getSelection()?.toString() ?? ''
}

/**
 * 把文本插入到输入元素的当前光标位置
 *
 * @param el - 输入框 / 文本域
 * @param text - 待插入文本
 * @returns 无返回值；失败时抛错由调用方提示
 */
function insertAtCursor(el: HTMLInputElement | HTMLTextAreaElement, text: string): void {
  const start = el.selectionStart ?? el.value.length
  const end = el.selectionEnd ?? el.value.length
  el.setRangeText(text, start, end, 'end')
  // setRangeText 改的是 value，不触发 input 事件；Vue 的 v-model 靠它同步，
  // 不发一次就等于"粘贴成功但界面上没变"
  el.dispatchEvent(new Event('input', { bubbles: true }))
}

export const useContextMenuStore = defineStore('contextMenu', () => {
  /** 当前菜单（全应用唯一） */
  const menu = ref<CtxMenuState | null>(null)

  /**
   * 在指定位置弹出菜单
   *
   * 空菜单不弹：那是一套没有对象的空壳，只会挡住用户视线。
   *
   * @param options - 菜单项、动作、坐标与焦点锚点
   * @returns 无返回值
   */
  function open(options: CtxOpenOptions): void {
    if (!options.items.length) {
      menu.value = null
      return
    }
    menu.value = { ...options }
  }

  /**
   * 关闭菜单
   *
   * 键盘打开的菜单在关闭后把焦点还给来源行——否则用户的 Tab 位置会掉到 body，
   * 下一次 Tab 从页面顶部重新开始，等于丢了位置。
   *
   * @param restoreFocus - 是否归还焦点（执行动作后由调用方决定）
   * @returns 无返回值
   */
  function close(restoreFocus = true): void {
    const opened = menu.value
    menu.value = null
    if (!restoreFocus || !opened?.viaKeyboard) return
    const anchor = opened.anchor
    if (!anchor || !anchor.isConnected) return
    // 等一帧：动作可能重渲染了列表（例如删除事件），旧节点会被替换
    requestAnimationFrame(() => anchor.focus())
  }

  /**
   * 执行某一项
   *
   * 先关菜单再跑动作：动作可能打开弹窗（编辑订阅 / 确认框），菜单留到那时才关
   * 会在弹窗之上残留一层浮层面板。
   *
   * @param key - 菜单项的 key
   * @returns 动作完成时 resolve；失败已用弹窗告知用户
   */
  async function select(key: string): Promise<void> {
    const opened = menu.value
    if (!opened) return
    const action = opened.actions[key]
    close()
    if (!action) return
    try {
      await action()
    } catch (e) {
      // 失败必须说出来：菜单点了没反应，用户只会以为功能没实现
      await showAlert({
        title: '操作失败',
        message: e instanceof Error ? e.message : String(e),
      })
    }
  }

  /**
   * 打开编辑区菜单（输入框 / 文本域 / 可编辑区）
   *
   * 这是「一刀切禁掉右键」的唯一例外。粘贴优先走 `execCommand`（WebView 内
   * 通常放行），失败再退到 `navigator.clipboard.readText()`；两条都失败时提示
   * 用快捷键——不同 WebView 的剪贴板权限差异很大，硬扛只会得到一个静默失败的按钮。
   *
   * @param el - 触发右键的输入元素
   * @param x - 视口 x
   * @param y - 视口 y
   * @returns 无返回值
   */
  function openEditable(el: HTMLElement, x: number, y: number): void {
    const hasSelection = selectedTextOf(el).length > 0
    const readOnly =
      (el as HTMLInputElement).readOnly === true ||
      (el as HTMLTextAreaElement).readOnly === true

    /** 复制：先试 execCommand，失败退到剪贴板 API */
    async function copy(): Promise<void> {
      const text = selectedTextOf(el)
      if (!text) return
      if (document.execCommand?.('copy')) return
      await navigator.clipboard.writeText(text)
    }

    open({
      scope: 'editable',
      x,
      y,
      anchor: el,
      items: [
        {
          key: 'cut',
          label: '剪切',
          icon: CTX_ICONS.cut,
          disabled: !hasSelection || readOnly,
        },
        {
          key: 'copy',
          label: '复制',
          icon: CTX_ICONS.copy,
          disabled: !hasSelection,
        },
        { key: 'sep-1', separator: true },
        {
          key: 'paste',
          label: '粘贴',
          icon: CTX_ICONS.paste,
          disabled: readOnly,
        },
        {
          key: 'selectAll',
          label: '全选',
          icon: CTX_ICONS.selectAll,
          // 内容为空时全选没有意义
          disabled:
            el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement
              ? el.value.length === 0
              : false,
        },
      ],
      actions: {
        cut: async () => {
          if (!document.execCommand?.('cut')) throw new Error('这条内容不支持剪切，请用 Ctrl+X')
        },
        copy,
        paste: async () => {
          if (document.execCommand?.('paste')) return
          let text = ''
          try {
            text = await navigator.clipboard.readText()
          } catch {
            throw new Error('系统未允许读取剪贴板，请用 Ctrl+V 粘贴')
          }
          if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
            insertAtCursor(el, text)
          } else {
            document.execCommand?.('insertText', false, text)
          }
        },
        selectAll: () => {
          if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
            el.select()
            return
          }
          const range = document.createRange()
          range.selectNodeContents(el)
          const sel = window.getSelection()
          sel?.removeAllRanges()
          sel?.addRange(range)
        },
      },
    })
  }

  return { menu, open, close, select, openEditable }
})

// 开发期热更新：少了这段，新增的 action 会在热更新后变成 undefined，
// 界面表现是「点了没反应」，且没有报错。
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useContextMenuStore, import.meta.hot))
}
