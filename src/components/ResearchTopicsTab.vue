<template>
  <!-- ═══ Tab：主题 ═══
       主题是**跨实体的研究对象**：固态电池、低空经济、关税落地。
       它和「实体管理」不是同一层——实体回答"盯哪家公司"，主题回答"在看哪个问题"。
       一个主题横跨 N 个实体，一个实体也同时属于 N 个主题。

       本页签只做"建 / 改名 / 归档 / 删"，不做归属维护：
       文章归属由抽取链路写入（AI），或在文章里手动勾选；
       在主题侧再放一套"选文章"入口，会长出第二个写同一件事的地方。 -->
  <div class="m-body tp">
    <header class="tp-head">
      <span v-if="store.topics.length > 0" class="tp-count">{{ store.topics.length }} 个主题</span>
      <span class="tp-spacer"></span>
      <!-- 归档不是删除：历史归属要留着回看。默认藏起来是因为归档主题已经不在
           日常视野里，摆在列表里只会稀释"最近在发酵的是哪几个"这个读数。 -->
      <label class="tp-archived-toggle">
        <input v-model="showArchived" type="checkbox" @change="onToggleArchived" />
        显示已归档
      </label>
      <button class="btn btn-primary btn-sm" type="button" @click="openCreate">+ 新建主题</button>
    </header>

    <p class="tp-tip">
      主题记的是<b>问题</b>，不是公司。文章入库时由抽取模型按这里的「边界」判断归属——
      边界写得清不清，直接决定这个主题里装的是干货还是噪音。
    </p>

    <div v-if="store.error" class="tp-error">{{ store.error }}</div>
    <div v-if="store.loading && store.topics.length === 0" class="tp-empty">加载中…</div>

    <div v-else-if="store.topics.length === 0" class="tp-empty">
      <p class="tp-empty-title">还没有主题</p>
      <p class="tp-empty-desc">
        一个主题是一段持续跟踪的问题，比如「固态电池量产进度」「关税对出口链的影响」。
        建好之后，新入库的文章会被自动归到相关主题下，事件也能按主题筛。
      </p>
      <button class="btn btn-default btn-sm" type="button" @click="openCreate">新建第一个主题</button>
    </div>

    <ul v-else class="tp-list">
      <li
        v-for="t in store.topics"
        :key="t.id"
        class="tp-item"
        :class="{ 'is-archived': t.status === 'archived' }"
      >
        <div class="tp-main">
          <div class="tp-title-row">
            <span class="tp-name">{{ t.name }}</span>
            <span v-if="t.industryName" class="tp-industry">{{ t.industryName }}</span>
            <span v-if="t.status === 'archived'" class="tp-off">已归档</span>
          </div>
          <p v-if="t.definition" class="tp-def">{{ t.definition }}</p>
          <span class="tp-meta">
            {{ t.articleCount }} 篇文章 · 近 30 天 {{ t.eventCount30d }} 条事件
          </span>
        </div>
        <div class="tp-actions">
          <button class="btn btn-sm btn-quiet" type="button" @click="openEdit(t)">编辑</button>
          <button
            class="btn btn-sm btn-quiet"
            type="button"
            :title="t.status === 'active' ? '归档后不再自动归属新文章，历史归属保留' : '恢复为活跃主题'"
            @click="toggleStatus(t)"
          >
            {{ t.status === 'active' ? '归档' : '恢复' }}
          </button>
          <button
            class="btn btn-icon btn-quiet btn-quiet-danger"
            type="button"
            title="删除（有文章归属时会被拒绝，先改归档）"
            @click="remove(t)"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="3 6 5 6 21 6"></polyline>
              <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path>
            </svg>
          </button>
        </div>
      </li>
    </ul>

    <TopicEditModal :open="editOpen" :topic-id="editingId" @close="editOpen = false" />
  </div>
</template>

<script setup lang="ts">
/**
 * 主题页签
 *
 * # 职责
 * 主题的增删改与归档/恢复。列表按"近 30 天事件数"排序（后端给的顺序），
 * 因为这个列表的读法是"哪个题目最近有动静"，不是"我什么时候建的"。
 *
 * # 挂载语义
 * 由 `ResearchWorkbench` 以 `v-show` 常驻挂载，故只在挂载时拉一次；
 * 增删改由本页签自己触发 `store.load()` 刷新。别处（抽取链路）产生的归属变化
 * 不推送——归属只在文章侧可见时才有意义，切回本页签时重新拉一次即可，
 * 为此加事件总线得不偿失。
 */

import { onMounted, ref } from 'vue'
import TopicEditModal from './topics/TopicEditModal.vue'
import { useTopicsStore, type Topic } from '@/stores/topics'
import { useToastStore } from '@/stores/toast'

const store = useTopicsStore()
const toast = useToastStore()

const showArchived = ref(false)
const editOpen = ref(false)
const editingId = ref<number | null>(null)

onMounted(() => {
  store.load(false)
})

/** 切换"显示已归档"：重新拉取（归档项只有明确要看时才带出，不本地过滤） */
function onToggleArchived() {
  store.load(showArchived.value)
}

/** 新建：清空 editingId 再开弹窗——同一个弹窗承担两种模式，不清会变成"编辑上一条" */
function openCreate() {
  editingId.value = null
  editOpen.value = true
}

/** 编辑指定主题 */
function openEdit(t: Topic) {
  editingId.value = t.id
  editOpen.value = true
}

/** 归档 / 恢复：成功后列表顺序会变（事件数排序 + 归档沉底），交由 store 重拉 */
async function toggleStatus(t: Topic) {
  try {
    await store.setStatus(t.id, t.status === 'active' ? 'archived' : 'active')
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  }
}

/**
 * 删除主题
 *
 * 有归属时后端会拒绝并给出"先移除归属或改为归档"的人话理由——
 * 这里不做前端拦截：前端拦不住并发，最终判据只能在后端。
 */
async function remove(t: Topic) {
  try {
    await store.remove(t.id)
  } catch (e) {
    toast.show(e instanceof Error ? e.message : String(e))
  }
}
</script>

<style scoped>
/* 页签根带 .m-body：内边距与滚动由工作台外壳统一（见 ResearchWorkbench 注释）。
   本组件只补页签内的排版细节。 */
.tp {
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
}
.tp-head {
  display: flex;
  align-items: center;
  gap: var(--sp-3);
}
.tp-count {
  font-size: 12px;
  color: var(--text-tertiary);
}
.tp-spacer {
  flex: 1 1 auto;
}
.tp-archived-toggle {
  display: inline-flex;
  align-items: center;
  gap: var(--sp-05);
  font-size: 12px;
  color: var(--text-secondary);
  cursor: pointer;
  user-select: none;
}
/* 提示语是"这个页签怎么用"的说明，不是装饰：主题的边界定义会进入抽取提示词，
   不写这句，用户会把定义当成随便填的备注 */
.tp-tip {
  margin: 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-secondary);
}
.tp-tip b {
  color: var(--text-primary);
  font-weight: 600;
}
.tp-error {
  font-size: 12px;
  color: var(--danger, #d33);
}
.tp-empty {
  padding: var(--sp-8) var(--sp-4);
  text-align: center;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--sp-2);
}
.tp-empty-title {
  margin: 0;
  font-size: 14px;
  color: var(--text-primary);
}
.tp-empty-desc {
  margin: 0;
  max-width: 460px;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-secondary);
}
.tp-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}
.tp-item {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-3);
  padding: var(--sp-15) var(--sp-3);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--fill);
  transition: background var(--m-tap) var(--m-ease-out);
}
.tp-item:hover {
  background: var(--fill-secondary);
}
/* 归档项降色但不隐藏：它仍在列表里（用户主动打开了开关），
   降色表达"这条不再参与日常归属"，不是一个"不可用"的判定 */
.tp-item.is-archived {
  opacity: 0.62;
}
.tp-main {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-025);
}
.tp-title-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  flex-wrap: wrap;
}
.tp-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}
.tp-industry,
.tp-off {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  line-height: 1.5;
}
.tp-industry {
  color: var(--text-secondary);
  background: var(--fill-secondary);
}
.tp-off {
  color: var(--text-tertiary);
  border: 1px solid var(--border);
}
.tp-def {
  margin: 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-secondary);
  /* 定义可能很长：两行收口，完整内容在编辑弹窗里看。
     让它无限撑高会把列表变成一篇篇文章，扫视成本远高于"点开看"。 */
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.tp-meta {
  font-size: 11px;
  color: var(--text-tertiary);
}
.tp-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-1);
  flex: 0 0 auto;
}
</style>
