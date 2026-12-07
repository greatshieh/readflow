<template>
  <!-- 收录材料（模块 5）：标题 + 可选来源 / 链接 + 正文。
       入口是订阅栏的「收录」按钮与 C 快捷键；Esc / 遮罩 / 焦点陷阱 / 滚动锁
       统一由 BaseModal 提供。表单是编辑副本，取消即丢弃。 -->
  <BaseModal :open="open" title="收录材料" size="lg" @close="emit('close')">
    <div class="mc-head">
      <span class="m-title">收录材料</span>
      <button class="mc-close" @click="emit('close')" aria-label="关闭">×</button>
    </div>
    <!-- 失败原因内联展示：收录是单条动作，错误（超长 / 空标题）就在表单旁边说 -->
    <div class="mc-msg" v-if="msg">{{ msg }}</div>
    <div class="mc-body">
      <div class="field">
        <label>标题</label>
        <input v-model="title" type="text" data-autofocus placeholder="例如：某部委关于低空经济试点的通知" />
      </div>
      <div class="field-row">
        <div class="field">
          <label>来源（可选）</label>
          <!-- 自填来源会替换列表里的「手动收录」标识：公告写部门、纪要写机构 -->
          <input v-model="source" type="text" placeholder="工信部 / 某券商策略会" />
        </div>
        <div class="field">
          <label>原文链接（可选）</label>
          <!-- 只存不抓：贴 URL 是为了日后能点回原文，不是让应用去抓网页 -->
          <input v-model="link" type="text" placeholder="https://…" />
        </div>
      </div>
      <div class="field field-grow">
        <label>正文</label>
        <textarea v-model="body" placeholder="粘贴正文。空行分段，段内换行原样保留。"></textarea>
        <p class="field-hint">
          只存粘贴内容，不抓取网页。入库后与订阅文章同权：参与实体评分、事件抽取与周期报告。
        </p>
      </div>
    </div>
    <div class="mc-foot">
      <button class="btn" @click="emit('close')">取消</button>
      <button class="btn btn-primary" :disabled="saving" @click="submit">
        {{ saving ? '收录中…' : '收录' }}
      </button>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 收录材料弹窗
 *
 * # 职责
 * 把用户粘贴的一段文本建成一条文章（`articles_create_manual`）。后端负责
 * 去重（标题 + 正文哈希）、建手动源、段落化转义与入库存库；本组件只做
 * 必填校验、忙碌态与错误提示。
 *
 * # 为什么不在这里刷新列表 / 弹成功提示
 * 收录后的副作用（未读数、当前列表、可点「查看」的提示）需要知道"用户现在
 * 在看哪个源"，那是 `FeedPanel` 的知识。本组件只上报 article id，由它编排。
 *
 * # 为什么要校验超长
 * 后端有同一组上限（标题 200 字 / 正文 20 万字 / 来源 60 字）。前端先拦一道
 * 是为了把错误显示在输入框旁，而不是让用户等一次往返才发现整篇贴不进去。
 */

import { ref, watch } from 'vue'
import BaseModal from './BaseModal.vue'

const props = defineProps<{
  /** 弹窗是否打开 */
  open: boolean
}>()

const emit = defineEmits<{
  /** 用户按 Esc / 点遮罩 / 点 × / 取消 / 收录成功后请求关闭 */
  (e: 'close'): void
  /** 收录成功：携带文章 ID，由调用方刷新列表与提示 */
  (e: 'saved', id: number): void
}>()

/** 标题（必填） */
const title = ref('')
/** 自填来源名（可选） */
const source = ref('')
/** 原文链接（可选，只存不抓） */
const link = ref('')
/** 正文纯文本（必填） */
const body = ref('')
/** 提交中状态：防连点产生两条同内容记录（后端去重，但没必要发两次） */
const saving = ref(false)
/** 内联错误提示 */
const msg = ref('')

// 每次打开清空：收录是新动作，不残留上一次粘贴的内容
watch(
  () => props.open,
  (open) => {
    if (!open) return
    title.value = ''
    source.value = ''
    link.value = ''
    body.value = ''
    msg.value = ''
  },
)

/**
 * 提交收录
 *
 * 成功：把 id 交给调用方并请求关闭；失败：错误留在弹窗里，输入不丢。
 *
 * @returns 无返回值；成功时副作用为库中新增一条文章
 */
async function submit() {
  if (saving.value) return
  const t = title.value.trim()
  const b = body.value.trim()
  if (!t) {
    msg.value = '标题不能为空'
    return
  }
  if (!b) {
    msg.value = '正文不能为空'
    return
  }
  if (t.length > 200) {
    msg.value = '标题过长（上限 200 字）'
    return
  }
  if (b.length > 200_000) {
    msg.value = '正文过长（上限 20 万字）'
    return
  }
  if (source.value.trim().length > 60) {
    msg.value = '来源名过长（上限 60 字）'
    return
  }
  saving.value = true
  msg.value = ''
  try {
    // 动态 import：Tauri 运行时模块按需加载（与各 store 一致）
    const { invoke } = await import('@tauri-apps/api/core')
    const id = await invoke<number>('articles_create_manual', {
      title: t,
      body: b,
      // 空串在 Rust 侧是合法值（Option<String> 用 null 表达"没填"）
      link: link.value.trim() || null,
      sourceName: source.value.trim() || null,
    })
    emit('saved', id)
    emit('close')
  } catch (e) {
    msg.value = e instanceof Error ? e.message : String(e)
  } finally {
    saving.value = false
  }
}
</script>

<style scoped>
/* 分段与 FeedAddModal 同构（头部 / 消息条 / 主体 / 底部）；
   面板外壳（遮罩 / 圆角 / 投影 / 宽度）由 BaseModal 提供，不再自绘。 */
.mc-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--sp-35) var(--sp-4);
  border-bottom: 1px solid var(--border);
}
.m-title {
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}
.mc-close {
  border: none;
  background: none;
  cursor: pointer;
  font-size: var(--fs-xl);
  line-height: 1;
  min-width: 32px;
  min-height: 32px;
  display: grid;
  place-items: center;
  margin: -8px -8px -8px 0;
  color: var(--text-tertiary);
}
.mc-close:hover { color: var(--text-primary); }
.mc-msg {
  color: var(--primary-text);
  background: var(--primary-tint);
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  padding: var(--sp-2) var(--sp-4);
  border-bottom: 1px solid var(--border);
}
.mc-body {
  padding: var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
  /* 面板是 max-height + overflow:hidden，自己并不滚。本区必须成为滚动容器，
     否则正文长时底部按钮会被推出可视区。min-height:0 是 flex 收缩的前提。 */
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}
.field { display: flex; flex-direction: column; gap: var(--sp-05); }
.field-row {
  display: grid;
  /* 来源通常比链接短，故不等分；窄窗下自动落成单列，避免两个输入框都挤成一条缝 */
  grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr);
  gap: var(--sp-3);
}
@media (max-width: 520px) {
  .field-row { grid-template-columns: minmax(0, 1fr); }
}
.field label {
  font-size: var(--fs-modal-label);
  font-weight: 500;
  line-height: var(--lh-modal-label);
  color: var(--text-secondary);
}
.field input,
.field textarea {
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 0 var(--sp-15);
  font-size: var(--fs-modal-label);
  background: var(--fill);
  color: var(--text-primary);
  outline: none;
  transition: box-shadow var(--m-tap) var(--m-ease-out);
}
.field input { height: 32px; }
.field textarea {
  /* 正文是主输入：给足高度，同时允许纵向拉伸；min-height 保证窄窗下仍可读 */
  min-height: 220px;
  padding: var(--sp-2) var(--sp-15);
  line-height: var(--lh-modal-body);
  resize: vertical;
  font-family: inherit;
}
.field input:focus,
.field textarea:focus { box-shadow: 0 0 0 1px var(--primary); }
.field-hint {
  margin: var(--sp-05) 0 0;
  font-size: var(--fs-modal-body);
  color: var(--text-secondary);
  line-height: var(--lh-modal-body);
}
.mc-foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--sp-2);
  padding: var(--sp-35) var(--sp-4);
  border-top: 1px solid var(--border);
  flex: 0 0 auto;
}
</style>
