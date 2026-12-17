<template>
  <div class="s-pane">
    <!-- ── 功能开关 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">功能</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">AI 摘要</div>
            <div class="srow-desc">在文章顶部生成结构化摘要</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="summaryEnabled" label="AI 摘要" />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">AI 翻译</div>
            <div class="srow-desc">一键翻译外文文章正文，译文与原文可对照</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="translationEnabled" label="AI 翻译" />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 模型 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">模型</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">默认模型</div>
            <div class="srow-desc">摘要与翻译使用的模型名，由下方 Base URL 提供</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="model.value"
              placeholder="如 agnes-2.5-flash"
              @blur="model.flush()"
            />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">API Base URL</div>
            <div class="srow-desc">无需包含 /chat/completions，系统自动补全端点</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="baseUrl.value"
              placeholder="https://apihub.agnes-ai.com/v1"
              @blur="baseUrl.flush()"
            />
          </div>
        </div>
        <!-- API Key 只写不读：打开设置不回填明文，是否已配置看标题后的状态徽标。
             否则用户每次打开都看到空输入框，会把"设计上不回填"误判成"上次没保存成功" -->
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">
              API Key
              <span class="row-status" :class="{ 'is-set': hasStoredKey }">
                {{ hasStoredKey ? '已配置' : '未配置' }}
              </span>
            </div>
            <div class="srow-desc">仅存本机 SQLite，不上传任何服务器；已配置时留空即不修改</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              type="password"
              v-model="apiKey"
              :placeholder="hasStoredKey ? '已保存（留空则不修改）' : 'sk-...'"
              autocomplete="off"
              @blur="commitApiKey"
              @keyup.enter="commitApiKey"
            />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 质疑模型（三席审查专用，可选）──────────────────────────────────
         三项全填才生效；留空则质疑席回退到默认模型，界面会如实标出"同模型"。 -->
    <section class="s-section">
      <div class="s-section-head">
        质疑模型
        <span class="row-status" :class="{ 'is-set': challengerConfigured }">
          {{ challengerConfigured ? '已配置' : '未配置（与默认模型相同）' }}
        </span>
      </div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">用途</div>
            <div class="srow-desc">
              只用于「审判断」的质疑席。同一个模型的偏好一致，质疑者更容易顺着立论者的框架走；
              换一个模型家族的质疑更独立。三项全填才生效，留空则与默认模型相同。
            </div>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">模型</div>
            <div class="srow-desc">质疑席使用的模型名</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="challengerModel.value"
              placeholder="如 gpt-5.5 / gemini-2.5-pro"
              @blur="challengerModel.flush()"
            />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">API Base URL</div>
            <div class="srow-desc">无需包含 /chat/completions，系统自动补全端点</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="challengerUrl.value"
              placeholder="https://api.example.com/v1"
              @blur="challengerUrl.flush()"
            />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">
              API Key
              <span class="row-status" :class="{ 'is-set': hasChallengerKey }">
                {{ hasChallengerKey ? '已配置' : '未配置' }}
              </span>
            </div>
            <div class="srow-desc">仅存本机 SQLite；已配置时留空即不修改</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              type="password"
              v-model="challengerKey"
              :placeholder="hasChallengerKey ? '已保存（留空则不修改）' : 'sk-...'"
              autocomplete="off"
              @blur="commitChallengerKey"
              @keyup.enter="commitChallengerKey"
            />
          </div>
        </div>
        <!-- 填了一部分但不完整：后端按"未配置"处理，这里必须说明，否则用户以为配上了 -->
        <div v-if="challengerPartial" class="srow">
          <div class="srow-info">
            <div class="srow-desc">三项没有填全：缺任意一项都按「未配置」处理，质疑席仍会用默认模型。</div>
          </div>
        </div>
      </div>
    </section>

    <!-- ── 本月用量 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">
        本月用量
        <button class="s-linkbtn" type="button" :disabled="usageLoading" @click="loadUsage">
          {{ usageLoading ? '读取中…' : '刷新' }}
        </button>
      </div>
      <div class="s-card">
        <!-- 服务商不回 usage 的调用不入表，所以这里明确写"有用量数据的调用"，
             不把次数说成"发起过的请求数" -->
        <div class="usage-sum">
          <div class="usage-cell">
            <span class="usage-num">{{ fmt(usage?.calls ?? 0) }}</span>
            <span class="usage-lbl">次调用</span>
          </div>
          <div class="usage-cell">
            <span class="usage-num">{{ fmt(usage?.promptTokens ?? 0) }}</span>
            <span class="usage-lbl">输入 token</span>
          </div>
          <div class="usage-cell">
            <span class="usage-num">{{ fmt(usage?.completionTokens ?? 0) }}</span>
            <span class="usage-lbl">输出 token</span>
          </div>
        </div>

        <div v-if="usageError" class="usage-empty">{{ usageError }}</div>
        <div v-else-if="!usage || usage.byScene.length === 0" class="usage-empty">
          本月还没有可统计的调用。服务商不返回用量数据的调用不计入。
        </div>
        <ul v-else class="usage-list">
          <li v-for="s in usage.byScene" :key="s.scene" class="usage-row">
            <span class="usage-scene">{{ s.scene }}</span>
            <span class="usage-vals">
              {{ fmt(s.calls) }} 次 · {{ fmt(s.promptTokens + s.completionTokens) }} token
            </span>
          </li>
        </ul>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 设置 · AI 设置 tab
 *
 * # 职责
 * 摘要 / 翻译总开关、默认模型、API Base URL 与 API Key。
 *
 * # 保存模型
 * 四个字段全部即改即存：开关与两个文本走 `useSettingField`，API Key 因为
 * 只写不读（打开不回填明文）单独处理——失焦或回车时提交一次，成功后立刻清空输入框，
 * 状态改由标题后的「已配置」徽标表达。
 *
 * 清空即"不修改"：后端不会因为读到空串就把旧密钥覆盖掉，这一点与旧版一致。
 */
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useSettingsStore } from '@/stores/settings'
import { useSettingFlag, useSettingText } from '@/composables/useSettingField'
import AppSwitch from './AppSwitch.vue'

/** 设置 store 实例：读写后端 settings 表 */
const settingsStore = useSettingsStore()

/** 两个功能开关：缺省开启（只认显式的 "0" 为关闭） */
const summaryEnabled = useSettingFlag('ai_summary_enabled', true)
const translationEnabled = useSettingFlag('ai_translation_enabled', true)

/** 默认模型与 Base URL（防抖 500ms 落库，失焦立即提交） */
const model = useSettingText('ai_agnes_model', '')
const baseUrl = useSettingText('ai_agnes_url', '')

/**
 * API Key 输入框（只写不读）
 *
 * 打开设置时刻意不回填明文，因此本 ref 只承载"用户本次新输入的密钥"。
 * 想知道库里到底有没有密钥，看 `hasStoredKey`，不要看这里。
 */
const apiKey = ref('')

/** 库中是否已存在密钥（读 store 缓存：保存成功后立即翻转，打字过程不影响） */
const hasStoredKey = computed(
  () => (settingsStore.getSetting('ai_agnes_key') ?? '').trim().length > 0
)

/**
 * 提交 API Key（失焦 / 回车触发）
 *
 * 空值视为"不修改"，直接返回；成功后清空输入框——明文不留在屏幕上，
 * 状态由「已配置」徽标体现，用户不会误以为"输入框空了 = 没保存"。
 */
async function commitApiKey(): Promise<void> {
  const next = apiKey.value.trim()
  if (!next) return
  try {
    await settingsStore.setSetting('ai_agnes_key', next)
    apiKey.value = ''
  } catch {
    // 失败时保留输入内容，让用户能直接重试或改正
  }
}

/* ─── 质疑模型（三席审查的第二模型，可选） */

/**
 * 质疑席的模型与 Base URL
 *
 * 键名前缀 `ai_challenger_` 与后端 `load_optional_provider(pool, "challenger")` 对应：
 * 三项全非空才算配置成功，缺任一项按"未配置"处理（不是故障）。
 */
const challengerModel = useSettingText('ai_challenger_model', '')
const challengerUrl = useSettingText('ai_challenger_url', '')

/** 质疑模型 API Key（同样只写不读） */
const challengerKey = ref('')

const hasChallengerKey = computed(
  () => (settingsStore.getSetting('ai_challenger_key') ?? '').trim().length > 0
)

/** 三项全非空 → 质疑席真的会用第二模型 */
const challengerConfigured = computed(
  () =>
    challengerModel.value.trim().length > 0 &&
    challengerUrl.value.trim().length > 0 &&
    hasChallengerKey.value
)

/**
 * 填了一部分但没填全
 *
 * 这个状态必须显式告知：后端把"缺一项"当未配置，用户看到自己填了两格会以为生效了，
 * 而实际质疑席还在用默认模型——静默的"配了但没生效"比明确失败更难发现。
 */
const challengerPartial = computed(() => {
  const filled = [
    challengerModel.value.trim().length > 0,
    challengerUrl.value.trim().length > 0,
    hasChallengerKey.value,
  ].filter(Boolean).length
  return filled > 0 && filled < 3
})

async function commitChallengerKey(): Promise<void> {
  const next = challengerKey.value.trim()
  if (!next) return
  try {
    await settingsStore.setSetting('ai_challenger_key', next)
    challengerKey.value = ''
  } catch {
    // 同上：失败保留输入
  }
}

/* ─── 本月用量  */

/** 单个场景的用量明细（与后端 `AiUsageScene` 的 camelCase 序列化对齐） */
interface UsageScene {
  scene: string
  calls: number
  promptTokens: number
  completionTokens: number
}

/** 本月用量汇总（与后端 `AiUsageSummary` 对齐） */
interface UsageSummary {
  month: string
  calls: number
  promptTokens: number
  completionTokens: number
  byScene: UsageScene[]
}

const usage = ref<UsageSummary | null>(null)
const usageLoading = ref(false)
const usageError = ref('')

/** 千分位：token 动辄六位数，不分组读起来要数位 */
function fmt(n: number): string {
  return n.toLocaleString('zh-CN')
}

/**
 * 读取本月用量
 *
 * 失败不弹全局提示：这块是只读统计，读不到时在卡片里给一句话即可，
 * 不值得为它打断用户正在做的事。
 */
async function loadUsage(): Promise<void> {
  if (usageLoading.value) return
  usageLoading.value = true
  usageError.value = ''
  try {
    usage.value = await invoke<UsageSummary>('ai_usage_summary')
  } catch (e) {
    usageError.value = `读取失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    usageLoading.value = false
  }
}

onMounted(loadUsage)
</script>
