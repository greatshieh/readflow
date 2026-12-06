<template>
  <!-- 要闻速览图弹窗：预览 + 导出。
       预览用的就是导出那张画布（见 utils/shareCardCanvas），不做第二套 DOM 版式。 -->
  <BaseModal :open="open" title="要闻速览图" size="lg" @close="close">
    <div class="sc-head">
      <div class="sc-title">
        <h3>要闻速览图</h3>
        <p class="sc-sub">把昨天的全部信息源归纳成一份图文，导出 1080 宽长图</p>
      </div>
      <button class="sc-close" type="button" aria-label="关闭" @click="close">×</button>
    </div>

    <div class="sc-body">
      <!-- 加载中：给出正在做什么，而不是一个转圈 -->
      <div v-if="loading" class="sc-state">
        <p>正在归纳昨天的报道…</p>
        <p class="sc-hint">模型会先理出主题，再写标题、结论与要点，可能要二三十秒</p>
      </div>

      <!-- 失败：区分"没配模型"和"真出错"，用户知道下一步做什么 -->
      <div v-else-if="error" class="sc-state">
        <p>{{ error }}</p>
        <button class="sc-btn" type="button" @click="generate(false)">重试</button>
      </div>

      <!-- 没有素材：给出口，不显示半张空图 -->
      <div v-else-if="!card || card.topics.length === 0" class="sc-state">
        <p>昨天还没有可归纳的文章</p>
        <p class="sc-hint">{{ card?.fallbackReason || '先去读几篇，或者检查订阅源昨天是否抓到了内容' }}</p>
        <button class="sc-btn" type="button" @click="goReading">去阅读</button>
      </div>

      <template v-else>
        <!-- 画布预览：按容器宽度缩放；高度随内容（定宽长图），预览框内滚动 -->
        <div class="sc-preview">
          <canvas ref="canvasEl" class="sc-canvas" aria-label="要闻速览图预览"></canvas>
        </div>

        <!-- 图上不放条数（那是给人看「昨天发生了什么」的图，不是统计报表），
             这里补上口径与自查提醒 -->
        <p class="sc-meta">
          覆盖 {{ card.coverage }} · {{ card.stats.articles }} 篇 · {{ card.stats.feeds }} 个源 ·
          发布前建议核对人名、数字与原文是否一致
        </p>
        <!-- 长图是刻意的：不压行距、不砍要点，高度随内容增长 -->
        <p class="sc-hint">图片宽度固定 1080，高度随内容增长；预览可上下滚动。</p>
        <!-- 降级说清"缺什么、去哪补"，不要只留一句"未使用模型" -->
        <p v-if="!card.aiUsed" class="sc-hint">
          还没有归纳出标题与要点：{{ card.fallbackReason || '模型没有返回可用结果' }}
        </p>
        <p v-else-if="card.fallbackReason" class="sc-hint">{{ card.fallbackReason }}</p>
        <!-- 有内容因数字对不上素材被丢弃时说明条数：图上不留痕迹，这里必须交代 -->
        <p v-if="card.droppedNumbers" class="sc-hint">
          有 {{ card.droppedNumbers }} 条内容因数字在素材中找不到出处被丢弃（图上不显示）
        </p>
        <p class="sc-privacy">图片会保存到你选择的位置，之后不再受本地数据库保护。</p>
      </template>
    </div>

    <div class="sc-foot" v-if="card && card.topics.length > 0">
      <button
        class="sc-btn ghost"
        type="button"
        :disabled="loading || saving || rendering"
        title="重新调用模型归纳，覆盖已生成的这一份（措辞与取舍都会变）"
        @click="regenerate"
      >
        重新归纳
      </button>
      <button class="sc-btn primary" type="button" :disabled="saving || rendering" @click="savePng">
        {{ saving ? '保存中…' : rendering ? '绘制中…' : '保存图片' }}
      </button>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 要闻速览图弹窗
 *
 * # 职责
 * 取数据（`share_card_generate`）→ 画到 Canvas → 预览 → 导出 PNG（`share_card_save`）。
 *
 * # 窗口
 * 固定**昨天整日**，由后端决定，前端不传参。与阅读区里的日报同口径：
 * 早上发朋友圈的人要看的是昨天白天发生了什么。
 *
 * # 为什么只有"重新归纳"没有编辑
 * 编辑条目会把这张图变成一个小编辑器，成本远超收益。归纳不满意时的正确动作是
 * 重新生成一次，而不是逐条改字——真要逐条改，用户会去写一条动态而不是发图。
 *
 * # 降级
 * 模型不可用时后端会退回纯提纲版（行业名 + 几条标题），这里照常预览，
 * 只在元信息行注明缺什么。出一张朴素的图好过点完按钮什么都没有。
 */
import { nextTick, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseModal from './BaseModal.vue'
import { showConfirm } from '@/stores/modal'
import { useUiStore } from '@/stores/ui'
import { useShareCardStore } from '@/stores/shareCard'
import { cardToPng, drawShareCard, CARD_W, CARD_MIN_H, type ShareCard } from '@/utils/shareCardCanvas'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ (e: 'close'): void }>()

const uiStore = useUiStore()
const shareCardStore = useShareCardStore()

const loading = ref(false)
const saving = ref(false)
/** 正在往画布上画（字体就绪 + 逐帧绘制），期间不允许导出 */
const rendering = ref(false)
const error = ref('')
const card = ref<ShareCard | null>(null)
const canvasEl = ref<HTMLCanvasElement | null>(null)

/**
 * 取数据并重绘
 *
 * # 默认不重新归纳
 * 同一覆盖日期在后端已有存档，打开即读回那一份——图上写着哪天的事，就该每天
 * 看都一样。只有「重新归纳」按钮才 `force`，因为重跑会换一批措辞与取舍，
 * 换掉的是已经发出去的那张图。
 *
 * @param force - 忽略存档，重新调模型归纳
 */
async function generate(force = false) {
  loading.value = true
  error.value = ''
  try {
    const data = await invoke<ShareCard>('share_card_generate', { force })
    card.value = data
    // ⚠ 必须**先关 loading 再等渲染**：画布在 `v-if="loading"` 的 v-else 分支里，
    // loading 还是 true 时整个预览分支都没挂载，nextTick 之后 canvasEl 仍是 null，
    // 绘制会被静默跳过——用户看到的是一块空白（保存出来是一张 300×150 的白图）。
    loading.value = false
    await nextTick()
    if (canvasEl.value && data.topics.length > 0) {
      rendering.value = true
      try {
        await drawShareCard(canvasEl.value, data)
      } finally {
        rendering.value = false
      }
      // 绘制成功才记账：首页据此显示"昨天归纳了哪几块"。
      // 放在绘制之前的话，绘制失败时首页会说"已生成"，点进来却是空白。
      shareCardStore.remember({
        date: data.date,
        coverage: data.coverage,
        title: data.title,
        topics: data.topics.map((t) => t.name),
      })
    }
  } catch (e) {
    // Tauri 的 reject 是字符串
    error.value = String(e)
    card.value = null
  } finally {
    loading.value = false
    rendering.value = false
  }
}

/**
 * 重新归纳（覆盖已存档的这一期）
 *
 * 必须确认：存档是按覆盖日期唯一的，**没有历史版本**（`share_cards` 主键即日期）。
 * 早上已经发出去的那张图在朋友圈里不会变，但本机这一份会被换掉——之后每次打开
 * 看到的都是新的一版。无声覆盖会破坏「同一期永远一样」这条承诺，所以要用户点头。
 */
async function regenerate() {
  const ok = await showConfirm({
    title: '重新归纳这一期？',
    message: `将覆盖「${card.value?.coverage ?? '昨天'}」已生成的版本，之前的措辞与取舍不再保留。`,
  })
  if (!ok) return
  await generate(true)
}

/** 保存：画布 → PNG base64 → 系统另存为 */
async function savePng() {
  if (!canvasEl.value || !card.value) return
  // 画布仍是默认 300×150 说明这一轮还没画上去（绘制在等字体就绪）：
  // 此时导出会得到一张白图，宁可提示一句也不要悄悄存错东西。
  // 高度不再是固定值（长图），只校验宽度与下限。
  if (canvasEl.value.width !== CARD_W || canvasEl.value.height < CARD_MIN_H) {
    error.value = '图还没画完，稍等一下再保存'
    return
  }
  saving.value = true
  try {
    const base64 = cardToPng(canvasEl.value)
    const name = `readflow-${card.value.date.replace(/\./g, '-')}`
    const saved = await invoke<string | null>('share_card_save', {
      defaultName: name,
      pngBase64: base64,
    })
    if (saved) emit('close')
  } catch (e) {
    error.value = `保存失败：${String(e)}`
  } finally {
    saving.value = false
  }
}

/** 空态出口：关掉弹窗并进阅读 */
function goReading() {
  emit('close')
  uiStore.setMainView('articles')
}

function close() {
  emit('close')
}

// 每次打开都重新取数：昨天的图不该留在屏幕上
watch(
  () => props.open,
  (val) => {
    if (!val) return
    card.value = null
    error.value = ''
    void generate()
  },
)
</script>

<style scoped>
.sc-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  padding: var(--sp-4) var(--sp-5);
  border-bottom: 1px solid var(--border);
}
.sc-title h3 {
  margin: 0;
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}
.sc-sub {
  margin: 2px 0 0;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}
.sc-close {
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
.sc-close:hover { color: var(--text-primary); }

.sc-body {
  padding: var(--sp-4) var(--sp-5);
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  overflow-y: auto;
  min-height: 0;
  flex: 1 1 auto;
}

/* 预览容器：画布宽 100%，高度按 4:5 由画布自身撑开 */
.sc-preview {
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  /* 定宽长图：按宽度缩放后可能很高，预览框限高并在框内滚动，
     否则一条两千像素的图会把「保存图片」顶到屏幕外 */
  max-height: 52vh;
  overflow-y: auto;
  overflow-x: hidden;
  background: var(--surface);
  box-shadow: var(--shadow-xs);
}
.sc-canvas {
  display: block;
  width: 100%;
  height: auto;
}

.sc-meta,
.sc-privacy {
  margin: 0;
  font-size: var(--fs-modal-meta);
  line-height: var(--lh-modal-meta);
  color: var(--text-tertiary);
}
.sc-privacy { color: var(--text-tertiary); opacity: 0.9; }

.sc-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-8) var(--sp-4);
  text-align: center;
  color: var(--text-secondary);
}
.sc-state p {
  margin: 0;
  font-size: var(--fs-modal-body);
  line-height: var(--lh-modal-body);
}
.sc-hint {
  font-size: var(--fs-modal-meta) !important;
  color: var(--text-tertiary);
}

.sc-foot {
  display: flex;
  gap: var(--sp-2);
  padding: var(--sp-3) var(--sp-5);
  border-top: 1px solid var(--border);
}
.sc-btn {
  height: 34px;
  padding: 0 var(--sp-4);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
  color: var(--text-secondary);
  font-size: var(--fs-modal-label);
  cursor: pointer;
}
.sc-btn:hover:not(:disabled) {
  border-color: var(--primary);
  color: var(--primary);
}
.sc-btn.primary {
  margin-left: auto;
  background: var(--primary-solid);
  border-color: var(--primary-solid);
  color: var(--tone-fg);
}
.sc-btn.primary:hover:not(:disabled) {
  color: var(--tone-fg);
  filter: brightness(0.95);
}
.sc-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
</style>
