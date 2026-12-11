<template>
  <!-- 判断编年史：一个标的"我什么时候开始盯、期间怎么变、后来对了没有"。
       三段分别对应头部数字、覆盖起点、时间线本身。

       为什么放在实体仪表盘与覆盖清单两处：仪表盘是"我正在看这只票"时的上下文，
       覆盖清单是"我回头扫一遍盯了什么"时的上下文。两者都会问同一个问题，
       而答案只有一份实现——两处各写一遍，口径必然分叉。 -->
  <section class="tlc">
    <header class="tlc-head">
      <h4 class="tlc-h">判断编年史</h4>
      <span v-if="summary" class="tlc-verdict">
        已判定 {{ summary.judged }} / {{ summary.thesisTotal }} 条
        <template v-if="summary.judged > 0">
          · 对 {{ summary.correct }} · 错 {{ summary.wrong }}
        </template>
      </span>
    </header>

    <div v-if="loading" class="tlc-state">加载中…</div>
    <div v-else-if="error" class="tlc-state tlc-error">{{ error }}</div>

    <template v-else-if="timeline">
      <!-- 起点：没有加入过覆盖时不显示这一行，而不是显示一个假日期 -->
      <p v-if="summary?.firstTrackedAt" class="tlc-start">
        <b>开始关注</b>{{ summary.firstTrackedAt.slice(0, 10) }} · 已盯
        {{ daysTracked }} 天
      </p>
      <p v-else class="tlc-start is-empty">
        <b>开始关注</b>还没加入过覆盖清单——编年史只记判断与备忘的痕迹
      </p>

      <!-- 判定口径不给胜率：样本少时"对 2 错 1 = 67%"是伪精确。
           样本不足直接说样本不足。 -->
      <p v-if="summary && summary.judged > 0 && summary.judged < MIN_JUDGED" class="tlc-note">
        只判定过 {{ summary.judged }} 条，这个数还看不出准不准——先继续记。
      </p>

      <p v-if="timeline.items.length === 0" class="tlc-empty">
        这个标的还没有任何痕迹。写一条判断、挂一条证据、记一条待跟，都会出现在这里。
      </p>

      <ol v-else class="tlc-list">
        <li v-for="(it, i) in shownItems" :key="`${it.at}-${it.kind}-${i}`" class="tlc-item">
          <span class="tlc-dot" :class="`k-${it.kind}`" aria-hidden="true"></span>
          <div class="tlc-body">
            <div class="tlc-row">
              <span class="tlc-title">{{ it.title }}</span>
              <span class="tlc-at">{{ it.at.slice(0, 10) }}</span>
            </div>
            <p v-if="it.detail" class="tlc-detail">{{ it.detail }}</p>
            <!-- 挂在哪条判断下：跨论点的痕迹混在一条时间线上时，
                 不标出来用户会以为这条是关于别的判断的 -->
            <p v-if="it.thesisStatement" class="tlc-thesis">
              关于「{{ it.thesisStatement }}」
            </p>
          </div>
        </li>
      </ol>

      <button
        v-if="timeline.items.length > LIMIT"
        class="btn btn-default btn-sm tlc-more"
        type="button"
        @click="expanded = !expanded"
      >
        {{ expanded ? '收起' : `展开全部 ${timeline.items.length} 条` }}
      </button>
    </template>
  </section>
</template>

<script setup lang="ts">
/**
 * 判断编年史卡片
 *
 * # 职责
 * 渲染一个标的的全部痕迹（覆盖档位变更 / 立论 / 置信与状态改写 / 复查处置 /
 * 挂证据 / 三席审查 / 记待跟 / 待跟落幕），以及头部的对错统计。
 *
 * # 口径不在这里定
 * 对错由后端 `calibration::resolve_outcome` 算好（`verified` = 判据成立 = 原判断错）。
 * 本组件**不自己判**"什么算对"——前端再写一遍 `status === 'confirmed'`
 * 就等于造了第二份定义，而两处定义不会同时改。
 *
 * # 为什么默认只显示前若干条
 * 盯得久的标的可能有上百条痕迹。全展开会把仪表盘撑成一条长卷，
 * 而用户打开时想知道的通常是"最近变了什么"。
 */
import { computed, ref, watch } from 'vue'
import { useCoverageStore, type Timeline } from '@/stores/coverage'

const props = defineProps<{
  /** 标的 ID（null = 不渲染内容） */
  entityId: number | null
  /** 是否可见：不可见时不发请求（宿主常驻挂载，不能靠 onMounted 当"打开"信号） */
  active?: boolean
}>()

/** 默认显示的条数 */
const LIMIT = 12
/** 少于这么多条判定就不给准确率式的解读 */
const MIN_JUDGED = 20

const store = useCoverageStore()

const timeline = ref<Timeline | null>(null)
const loading = ref(false)
const error = ref('')
const expanded = ref(false)

const summary = computed(() => timeline.value?.summary ?? null)
const shownItems = computed(() =>
  expanded.value ? (timeline.value?.items ?? []) : (timeline.value?.items ?? []).slice(0, LIMIT),
)

/** 已盯天数：起点是 UTC 时间串，按本地日历算会差一天，这里只做粗略展示 */
const daysTracked = computed(() => {
  const start = summary.value?.firstTrackedAt
  if (!start) return 0
  const ms = Date.now() - new Date(`${start.replace(' ', 'T')}Z`).getTime()
  return Math.max(0, Math.floor(ms / 86_400_000))
})

async function load() {
  if (props.entityId === null) {
    timeline.value = null
    return
  }
  loading.value = true
  error.value = ''
  expanded.value = false
  try {
    timeline.value = await store.timeline(props.entityId)
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
    timeline.value = null
  } finally {
    loading.value = false
  }
}

// 宿主（仪表盘 / 覆盖清单）都是常驻挂载，用 `active` 而不是 onMounted 当"该加载了"的信号：
// 否则每打开一次工作台就白跑一次全库查询。
watch(
  () => [props.active !== false, props.entityId] as const,
  ([vis, id]) => {
    if (!vis || id === null) return
    void load()
  },
  { immediate: true },
)

/** 供宿主在数据变更后重拉（挂证据、落幕、改档位都会让编年史变旧） */
defineExpose({ reload: load })
</script>

<style scoped>
.tlc {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}

.tlc-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  flex-wrap: wrap;
}
.tlc-h {
  margin: 0;
  font-size: var(--fs-modal-section);
  font-weight: 600;
  line-height: var(--lh-modal-section);
  color: var(--text-primary);
}
.tlc-verdict {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}

.tlc-state {
  padding: var(--sp-3) 0;
  font-size: var(--fs-modal-body);
  color: var(--text-tertiary);
}
.tlc-error {
  color: var(--danger-text);
}

.tlc-start {
  margin: 0;
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-label);
  color: var(--text-secondary);
}
.tlc-start b {
  display: inline-block;
  min-width: 4.5em;
  margin-right: var(--sp-2);
  font-weight: 500;
  color: var(--text-tertiary);
}
.tlc-start.is-empty {
  color: var(--text-tertiary);
}

.tlc-note {
  margin: 0;
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}

.tlc-empty {
  margin: 0;
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  color: var(--text-tertiary);
}

.tlc-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
}
.tlc-item {
  display: flex;
  gap: var(--sp-2);
  padding: var(--sp-2) 0;
  border-top: 1px solid var(--border);
}
.tlc-item:first-child {
  border-top: none;
}

/* 类别色点：让"这一条是判断还是复查"在扫读时先于文字被区分。
   颜色只做辅助，标题里已经写清了是什么。 */
.tlc-dot {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  margin-top: 7px;
  border-radius: 50%;
  background: var(--text-tertiary);
}
.tlc-dot.k-coverage { background: var(--primary); }
.tlc-dot.k-thesis { background: var(--primary); }
.tlc-dot.k-revision { background: var(--text-secondary); }
.tlc-dot.k-review { background: var(--text-secondary); }
.tlc-dot.k-evidence { background: var(--text-tertiary); }
.tlc-dot.k-debate { background: var(--warning); }
.tlc-dot.k-watch,
.tlc-dot.k-watch_close { background: var(--warning); }

.tlc-body {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.tlc-row {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
}
.tlc-title {
  flex: 1 1 auto;
  min-width: 0;
  font-size: var(--fs-modal-label);
  line-height: var(--lh-modal-label);
  color: var(--text-primary);
}
.tlc-at {
  flex-shrink: 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}
.tlc-detail {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-secondary);
}
.tlc-thesis {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}

.tlc-more {
  align-self: flex-start;
}
</style>
