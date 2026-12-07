<template>
  <!-- 主题新建 / 编辑弹窗。
       字段只有三个：名称（必填）、一句话边界（可选但强烈建议）、归属行业（可选）。
       不在这里放"为该主题选文章"——归属由抽取链路写入，或到文章里手动勾选；
       在主题侧维护文章清单会长出第二套归属入口，两处写的同一件事必然对不上。 -->
  <BaseModal :open="open" :title="isEdit ? '编辑主题' : '新建主题'" size="sm" @close="emit('close')">
    <div class="th-head">
      <span class="th-title">{{ isEdit ? '编辑主题' : '新建主题' }}</span>
      <button class="th-close" type="button" aria-label="关闭" @click="emit('close')">×</button>
    </div>
    <!-- 失败原因内联：重名这类错误必须当场看到，弹全局提示会让人以为只是"没成功" -->
    <div v-if="error" class="th-msg">{{ error }}</div>
    <div class="th-body">
      <div class="field">
        <label>主题名</label>
        <input
          v-model="name"
          type="text"
          data-autofocus
          maxlength="30"
          placeholder="如 固态电池 / 低空经济 / 关税落地"
          @keydown.enter="submit"
        />
        <p class="field-hint">用「问题」而不是「公司」命名。具体公司是实体，不该建成主题。</p>
      </div>
      <div class="field">
        <label>一句话边界（可选）</label>
        <!-- 定义不只是给人看的：抽取时它会被注入提示词，模型靠它判断"这篇算不算这个主题"。
             写"哪些算、哪些不算"，比写一句口号有用得多。 -->
        <textarea
          v-model="definition"
          rows="3"
          maxlength="200"
          placeholder="哪些算、哪些不算。如：电解质材料、半固态与全固态路线、量产装车；不含消费电子的锂电池"
        ></textarea>
        <p class="field-hint">
          这段会随每篇文章一起喂给抽取模型，用来判断归属。写清边界比写得漂亮重要。
        </p>
      </div>
      <div class="field">
        <label>归属行业（可选）</label>
        <AppSelect v-model="industryId" :options="industryOptions" placeholder="不归属行业" />
        <p class="field-hint">行业是分类维度，主题是研究对象。同一个行业下可以有很多主题。</p>
      </div>
    </div>
    <div class="th-foot">
      <button class="btn" type="button" @click="emit('close')">取消</button>
      <button class="btn btn-primary" type="button" :disabled="saving || !name.trim()" @click="submit">
        {{ saving ? '保存中…' : '保存' }}
      </button>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 主题新建 / 编辑弹窗
 *
 * # 职责
 * 收集名称、边界定义、归属行业，交给 `topicsStore.create/update`。
 * 校验只做"必填 + 长度"，重名交给后端判——前端比对字符串判不了
 * "全角空格 vs 半角空格"这类只差一个码点的重名，后端 `UNIQUE` 才是唯一真相。
 *
 * # 编辑对象为何按 id 传入而不是整个 Topic
 * 打开后用户可能已改动字段，列表也可能被重新拉取；按 id 从 store 取当前值
 * 可以避免"编辑的是上一次拉取的快照"。
 */

import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseModal from '@/components/BaseModal.vue'
import AppSelect from '@/components/AppSelect.vue'
import { useTopicsStore } from '@/stores/topics'

const props = defineProps<{
  /** 是否打开 */
  open: boolean
  /** 编辑的主题 id；null = 新建 */
  topicId: number | null
}>()

const emit = defineEmits<{ (e: 'close'): void }>()

const store = useTopicsStore()

const name = ref('')
const definition = ref('')
/** 归属行业：0 = 不归属（AppSelect 只接受 string | number，故不用 null） */
const industryId = ref<number>(0)
const saving = ref(false)
const error = ref<string | null>(null)

const isEdit = computed(() => props.topicId !== null)

/** 行业选项：首项是"不归属"，其余来自 `industries_list`（失败静默，行业只是辅助） */
const industries = ref<{ id: number; name: string }[]>([])
const industryOptions = computed(() => [
  { value: 0, label: '不归属行业' },
  ...industries.value.map((i) => ({ value: i.id, label: i.name })),
])

/**
 * 每次打开时把表单重置成"新建空表单"或"该主题的当前值"
 *
 * 弹窗常驻挂载（关闭只是隐藏），不重置会残留上一次的输入。
 */
watch(
  () => props.open,
  async (open) => {
    if (!open) return
    error.value = null
    saving.value = false
    await loadIndustries()
    const t = props.topicId !== null ? store.topics.find((x) => x.id === props.topicId) : null
    name.value = t?.name ?? ''
    definition.value = t?.definition ?? ''
    industryId.value = t?.industryId ?? 0
  },
)

/** 行业清单只拉一次：行业是准静态数据 */
let industriesLoaded = false
async function loadIndustries() {
  if (industriesLoaded) return
  try {
    industries.value = await invoke<{ id: number; name: string }[]>('industries_list')
    industriesLoaded = true
  } catch (e) {
    console.warn('读取行业清单失败:', e)
  }
}

/** 提交：新建走 create、编辑走 update；成功后关闭，失败内联显示原因 */
async function submit() {
  const n = name.value.trim()
  if (!n || saving.value) return
  saving.value = true
  error.value = null
  try {
    const iid = industryId.value || null
    if (props.topicId !== null) {
      await store.update(props.topicId, n, definition.value.trim(), iid)
    } else {
      await store.create(n, definition.value.trim(), iid)
    }
    emit('close')
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    saving.value = false
  }
}
</script>

<style scoped>
/* 分段与 FeedAddModal 同构（头 / 消息条 / 主体 / 底），面板外壳由 BaseModal 提供 */
.th-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: var(--sp-35) var(--sp-4);
  border-bottom: 1px solid var(--border);
}
.th-title {
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}
.th-close {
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
.th-close:hover {
  color: var(--text-primary);
}
.th-msg {
  color: var(--primary-text);
  background: var(--primary-tint);
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
  padding: var(--sp-2) var(--sp-4);
  border-bottom: 1px solid var(--border);
}
.th-body {
  padding: var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-4);
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}
.field {
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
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
  padding: var(--sp-05) var(--sp-15);
  font-size: var(--fs-modal-label);
  background: var(--fill);
  color: var(--text-primary);
  outline: none;
  font-family: inherit;
  transition: box-shadow var(--m-tap) var(--m-ease-out);
}
.field input {
  height: 32px;
}
.field textarea {
  resize: vertical;
  min-height: 72px;
  line-height: var(--lh-modal-body);
}
.field input:focus,
.field textarea:focus {
  box-shadow: 0 0 0 1px var(--primary);
}
.field-hint {
  margin: var(--sp-05) 0 0;
  font-size: var(--fs-modal-body);
  color: var(--text-secondary);
  line-height: var(--lh-modal-body);
}
.th-foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: var(--sp-2);
  padding: var(--sp-35) var(--sp-4);
  border-top: 1px solid var(--border);
  flex: 0 0 auto;
}
</style>
