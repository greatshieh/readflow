<template>
  <!-- ═══ Tab：待审（抽取审核包）═══
       后台批量抽取命中的高风险事件先进暂存，人看过再入库。
       这里只做"接受 / 拒绝"两件事，不做编辑——要改就拒绝后重抽，
       多一套编辑语义就多一处与入库链路分叉的地方。

       为什么只拦这几类（而不是全量）：全量拦会让时间线停止更新，
       用户第一天就会关掉它。拦的是「错了之后我会基于它做判断」的事件。 -->
  <div class="m-body st">
    <header class="st-head">
      <span v-if="store.items.length > 0" class="st-count">{{ store.items.length }} 条待审</span>
      <span class="st-spacer"></span>
      <template v-if="store.items.length > 0">
        <button class="btn btn-sm" type="button" @click="toggleAll">
          {{ allChecked ? '全不选' : '全选' }}
        </button>
        <button
          class="btn btn-sm"
          type="button"
          :disabled="store.busy || selected.size === 0"
          @click="rejectSelected"
        >
          拒绝 {{ selected.size }} 条
        </button>
        <button
          class="btn btn-primary btn-sm"
          type="button"
          :disabled="store.busy || selected.size === 0"
          @click="acceptSelected"
        >
          接受 {{ selected.size }} 条
        </button>
      </template>
    </header>

    <p class="st-tip">
      这些是后台抽取时<b>没敢直接入库</b>的事件：会凭空造出一个新标的、指向你正在盯的标的、
      带强情感判定，或财务指标没抽到所属期间。接受后与普通事件走同一条入库路径；
      拒绝后这条不会自己回来，要重抽得手动触发。
    </p>

    <div v-if="store.error" class="st-error">{{ store.error }}</div>
    <div v-if="store.loading && store.items.length === 0" class="st-empty">加载中…</div>

    <div v-else-if="store.items.length === 0" class="st-empty">
      <p class="st-empty-title">没有待审事件</p>
      <p class="st-empty-desc">
        后台抽取命中的高风险事件会停在这里等你看。超过 30 天没处置的会过期丢弃，不会自动入库。
      </p>
    </div>

    <template v-else>
      <section v-for="group in groups" :key="group.key" class="st-group">
        <div class="st-group-head">
          <span class="st-group-t">{{ group.label }}</span>
          <span class="st-group-n">{{ group.items.length }} 条</span>
          <span class="st-spacer"></span>
          <button class="btn btn-mini btn-quiet" type="button" @click="selectGroup(group)">
            选这一批
          </button>
        </div>

        <label v-for="item in group.items" :key="item.id" class="st-item">
          <input
            type="checkbox"
            :checked="selected.has(item.id)"
            @change="toggle(item.id)"
          />
          <span class="st-item-main">
            <span class="st-item-top">
              <span class="st-risk" :class="`is-${item.riskKind}`">
                {{ riskLabel(item.riskKind) }}
              </span>
              <span class="st-entity">{{ item.event.canonical_name }}</span>
              <span class="st-meta">{{ eventTypeLabel(item.event.event_type) }}</span>
              <span class="st-meta">{{ item.event.event_date || '日期未给' }}</span>
            </span>
            <span class="st-fact">{{ item.event.fact }}</span>
            <span class="st-detail">{{ item.riskDetail }}</span>
            <span v-if="item.event.evidence" class="st-ev">原文：{{ item.event.evidence }}</span>
            <span class="st-src">
              <template v-if="item.articleLink">
                <a :href="item.articleLink" target="_blank" rel="noreferrer" @click.stop>
                  {{ item.articleTitle || '来源文章' }}
                </a>
              </template>
              <template v-else>{{ item.articleTitle || '来源文章已清理' }}</template>
              <template v-if="item.event.sentiment">
                · 情感 {{ item.event.sentiment }}
                <template v-if="item.event.sentiment_confidence != null">
                  （{{ item.event.sentiment_confidence.toFixed(2) }}）
                </template>
              </template>
              <template v-if="metricsText(item)">· 指标 {{ metricsText(item) }}</template>
            </span>
          </span>
        </label>
      </section>
    </template>
  </div>
</template>

<script setup lang="ts">
/**
 * 抽取审核包面板
 *
 * # 挂载语义
 * 与其余页签一致：v-show 常驻、挂载即加载。它不接收 `active` prop——
 * 待审条数很少、查询很轻，进入工作台时由内核刷一次角标即可。
 *
 * # 为什么按 batch_key 分组
 * 一次批量任务抽出的东西是一个整体：「这批抽了什么」比「这一条是什么」先被看到。
 * 混成一个长列表时，用户判断不出哪些是同一次跑出来的，也就无从整批接受或整批丢弃。
 *
 * # 为什么接受 / 拒绝都不可撤销
 * 接受会真的入库（可能新建实体），拒绝会让这条不再自动回来。两边都不是"再点一下就复原"
 * 的操作，所以按钮上不给"撤销"，也不做二次确认弹窗——重复确认会让逐条审阅变成折磨。
 */
import { computed, onMounted, ref } from 'vue'
import { useStagingStore, RISK_LABELS, type StagedItem } from '@/stores/staging'
import { useEventTypesStore } from '@/stores/eventTypes'
import { useToastStore } from '@/stores/toast'

const store = useStagingStore()
const eventTypesStore = useEventTypesStore()
const toast = useToastStore()

/** 勾选的暂存行 ID */
const selected = ref(new Set<number>())

const allChecked = computed(
  () => store.items.length > 0 && selected.value.size === store.items.length
)

/** 按 batch_key 分组，组序按首次出现顺序（后端已按创建时间倒序，不另排） */
const groups = computed<{ key: string; label: string; items: StagedItem[] }[]>(() => {
  const map = new Map<string, StagedItem[]>()
  for (const item of store.items) {
    const list = map.get(item.batchKey)
    if (list) list.push(item)
    else map.set(item.batchKey, [item])
  }
  return [...map.entries()].map(([key, items]) => ({ key, label: batchLabel(key), items }))
})

/** batch_key 形如 `20261216-201433`，展示成「12-16 20:14」 */
function batchLabel(key: string): string {
  const m = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})$/.exec(key)
  if (!m) return key
  return `${m[2]}-${m[3]} ${m[4]}:${m[5]}`
}

function riskLabel(kind: string): string {
  return RISK_LABELS[kind] ?? kind
}

function eventTypeLabel(value: string): string {
  return eventTypesStore.labelOf(value)
}

function metricsText(item: StagedItem): string {
  const m = item.event.financial_metrics
  if (!m || m.length === 0) return ''
  const names = m.map(([k, v]) => `${k} ${v}`).slice(0, 3)
  const period = item.event.financial_period
  return period ? `${names.join('、')}（${period}）` : names.join('、')
}

function toggle(id: number): void {
  const next = new Set(selected.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  selected.value = next
}

function toggleAll(): void {
  selected.value = allChecked.value ? new Set() : new Set(store.items.map((i) => i.id))
}

function selectGroup(group: { items: StagedItem[] }): void {
  const next = new Set(selected.value)
  for (const i of group.items) next.add(i.id)
  selected.value = next
}

async function acceptSelected(): Promise<void> {
  const ids = [...selected.value]
  if (ids.length === 0) return
  try {
    const n = await store.accept(ids)
    selected.value = new Set()
    toast.show(`已接受 ${ids.length} 条，写入 ${n} 条事件`)
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  }
}

async function rejectSelected(): Promise<void> {
  const ids = [...selected.value]
  if (ids.length === 0) return
  try {
    await store.reject(ids)
    selected.value = new Set()
    toast.show(`已拒绝 ${ids.length} 条`)
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  }
}

onMounted(() => {
  void store.load()
})
</script>

<style scoped>
/* 页签根带 .m-body：内边距与滚动由工作台外壳统一（见 ResearchWorkbench 注释）。 */
.st {
  gap: var(--sp-3);
}
.st-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.st-count {
  font-size: 12px;
  color: var(--text-tertiary);
}
.st-spacer {
  flex: 1 1 auto;
}
.st-tip {
  margin: 0;
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-secondary);
}
.st-tip b {
  color: var(--text-primary);
  font-weight: 600;
}
.st-error {
  font-size: 12px;
  color: var(--danger-text);
}
.st-empty {
  padding: var(--sp-8) var(--sp-4);
  text-align: center;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--sp-2);
}
.st-empty-title {
  margin: 0;
  font-size: 14px;
  color: var(--text-primary);
}
.st-empty-desc {
  margin: 0;
  max-width: 420px;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-tertiary);
}

.st-group + .st-group {
  margin-top: var(--sp-3);
}
.st-group-head {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  padding: var(--sp-05) 0;
  border-bottom: 1px solid var(--border);
}
.st-group-t {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
}
.st-group-n {
  font-size: 11px;
  color: var(--text-tertiary);
}

.st-item {
  display: flex;
  gap: var(--sp-2);
  padding: var(--sp-2);
  border-radius: 8px;
  cursor: pointer;
}
.st-item:hover {
  background: var(--hover-bg);
}
.st-item input {
  margin-top: 3px;
  flex: none;
}
.st-item-main {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.st-item-top {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: var(--sp-1) var(--sp-2);
}
/* 风险类别是这一条"为什么被拦"的第一眼信息，用语义色而不是统一灰：
   新标的（会造出一个实体）与缺期间的指标（只是噪音）不该读起来一样重。 */
.st-risk {
  font-size: 11px;
  font-weight: 600;
  padding: 1px 6px;
  border-radius: 4px;
  color: var(--text-secondary);
  background: var(--fill);
}
.st-risk.is-new_entity {
  color: var(--danger-text);
  background: var(--danger-fg);
}
.st-risk.is-covered_entity,
.st-risk.is-strong_sentiment {
  color: var(--warning-text);
  background: var(--fill);
}
.st-entity {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}
.st-meta {
  font-size: 11px;
  color: var(--text-tertiary);
}
.st-fact {
  font-size: 13px;
  line-height: 1.55;
  color: var(--text-primary);
}
.st-detail {
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-secondary);
}
.st-ev {
  font-size: 11px;
  line-height: 1.55;
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}
.st-src {
  font-size: 11px;
  color: var(--text-tertiary);
}
.st-src a {
  color: var(--text-secondary);
}
</style>
