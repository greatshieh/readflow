/**
 * 要闻速览图 · 会话内快照
 *
 * # 存在的原因
 * 首页产出段原本只有一句固定文案（"把昨天的要闻归纳成一张图"），点开前
 * 不知道这张图长什么样、讲的是什么。把最近一次生成的**元信息**
 * 记在内存里，首页就能显示"12-01 全天 · 设备国产化 / 衬底降价"。
 *
 * # 为什么不落库
 * 速览图的产物是 PNG，元信息只是"这次会话里看过什么"。落库就要考虑
 * 过期、清理、跨设备一致——而它唯一的用途是让首页那一格不空，重启后
 * 重新生成一次即可。真要长期留档，留的是导出的图片，不是这几个字。
 *
 * # 为什么只记标题与主题名，不记全文
 * 要点与事实加起来上千字，存进 store 也没人看；标题是"这张图想说什么"，
 * 主题名是"它讲了几块"，一行就能读完。需要细节时点开重新生成。
 */
import { acceptHMRUpdate, defineStore } from 'pinia'
import { ref } from 'vue'

/** 一次生成的快照（只保留首页用得上的部分） */
export interface ShareCardSnapshot {
  /** 生成日（`2026.12.02` 展示格式，与画布右上角一致） */
  date: string
  /** 覆盖区间（`12-01 全天`） */
  coverage: string
  /** 图上标题；模型没写出来时是"覆盖区间 + 收录篇数" */
  title: string
  /** 主题名，按图上的顺序 */
  topics: string[]
  /** 生成时间戳（毫秒），用于显示"几分钟前" */
  at: number
}

export const useShareCardStore = defineStore('shareCard', () => {
  /** 最近一次生成；null = 本次会话还没生成过 */
  const last = ref<ShareCardSnapshot | null>(null)

  /**
   * 记录一次生成
   *
   * 由 `ShareCardModal` 在拿到后端数据、成功绘制后调用。放在绘制之后：
   * 首页显示"已归纳"的前提是那张图真的出来了，否则用户点进去会看到空白。
   */
  function remember(snapshot: Omit<ShareCardSnapshot, 'at'>) {
    last.value = { ...snapshot, at: Date.now() }
  }

  return { last, remember }
})

// 开发期热更新：改本文件不重启也能保留当前状态
if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useShareCardStore, import.meta.hot))
}
