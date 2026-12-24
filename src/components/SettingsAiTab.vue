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
        <!-- 服务商预设：选完自动填 Base URL 与推荐模型，Key 仍由用户单独填；
             模型名与 URL 始终保持可手改，避免预设清单过时把用户锁死 -->
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">服务商预设</div>
            <div class="srow-desc">选服务商自动填地址与模型列表；以服务商控制台为准</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <select class="s-input" v-model="selectedProvider" @change="onProviderChange">
              <option value="">自定义（手填）</option>
              <option v-for="p in PROVIDER_PRESETS" :key="p.id" :value="p.id">{{ p.label }}</option>
            </select>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">默认模型</div>
            <div class="srow-desc">可从该服务商模型列表选，也可直接手填</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              :list="modelListId"
              v-model="model.value"
              placeholder="如 deepseek-flash"
              @change="onModelChange"
              @blur="model.flush()"
            />
            <datalist :id="modelListId">
              <option v-for="m in currentProviderModels" :key="m.name" :value="m.name">
                {{ m.note ?? '' }}
              </option>
            </datalist>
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
        <div class="srow" :class="{ 'is-highlighted': keyHighlight }">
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
        <!-- 深度思考：三态开关 + 独立档位；always_on 模型隐藏 off 且禁发关闭字段 -->
        <div v-if="currentModelMeta" class="srow">
          <div class="srow-info">
            <div class="srow-title">深度思考</div>
            <div class="srow-desc">{{ thinkingHint }}</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <select class="s-input" v-model="thinking" @change="onThinkingChange">
              <option value="auto">按模型推荐（auto）</option>
              <option value="on">开启（on）</option>
              <option v-if="!currentModelMeta.alwaysOn" value="off">关闭（off）</option>
            </select>
          </div>
        </div>
        <div v-if="currentModelMeta && thinking !== 'off' && thinkingEffortOptions.length" class="srow">
          <div class="srow-info">
            <div class="srow-title">思考档位</div>
            <div class="srow-desc">思考越深越慢、成本越高；以服务商参数族为准</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <select class="s-input" v-model="thinkingEffort.value">
              <option value="">服务端默认</option>
              <option v-for="e in thinkingEffortOptions" :key="e" :value="e">{{ e }}</option>
            </select>
          </div>
        </div>
        <div v-if="currentProviderPrivacy" class="srow">
          <div class="srow-info">
            <div class="srow-desc">{{ currentProviderPrivacy }}；切换预设即改变原文外发对象。</div>
          </div>
        </div>
        <div v-if="currentModelMeta && !currentModelMeta.thinking" class="srow">
          <div class="srow-info">
            <div class="srow-desc">未识别该模型的思考能力，不注入思考参数，沿用服务端默认行为。</div>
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
            <div class="srow-title">服务商预设</div>
            <div class="srow-desc">建议选与默认模型不同的厂商，保持质疑独立</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <select class="s-input" v-model="challengerProvider" @change="onChallengerProviderChange">
              <option value="">自定义（手填）</option>
              <option v-for="p in PROVIDER_PRESETS" :key="p.id" :value="p.id">{{ p.label }}</option>
            </select>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">模型</div>
            <div class="srow-desc">可从该服务商模型列表选，也可手填</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              :list="challengerListId"
              v-model="challengerModel.value"
              placeholder="如 gpt-5.6-luna"
              @change="onChallengerModelChange"
              @blur="challengerModel.flush()"
            />
            <datalist :id="challengerListId">
              <option v-for="m in challengerModels" :key="m.name" :value="m.name">
                {{ m.note ?? '' }}
              </option>
            </datalist>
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
import { useSettingChoice, useSettingFlag, useSettingText } from '@/composables/useSettingField'
import { PROVIDER_PRESETS, findModelMeta } from '@/modelPresets'
import AppSwitch from './AppSwitch.vue'

/** 设置 store 实例：读写后端 settings 表 */
const settingsStore = useSettingsStore()

/** 两个功能开关：缺省开启（只认显式的 "0" 为关闭） */
const summaryEnabled = useSettingFlag('ai_summary_enabled', true)
const translationEnabled = useSettingFlag('ai_translation_enabled', true)

/** 默认模型与 Base URL（防抖 500ms 落库，失焦立即提交） */
const model = useSettingText('ai_agnes_model', '')
const baseUrl = useSettingText('ai_agnes_url', '')

/* ─── 服务商预设 + 思考策略（与 Rust ai::reasoning 字段值一一对应） */

const modelListId = 'ai-provider-model-list'
const selectedProvider = ref('')
const keyHighlight = ref(false)
let highlightTimer: ReturnType<typeof setTimeout> | null = null

const thinking = useSettingChoice('ai_agnes_thinking', 'auto')
const thinkingEffort = useSettingText('ai_agnes_thinking_effort', '')
const thinkingFamily = useSettingText('ai_agnes_thinking_family', 'none')
const thinkingAlwaysOn = useSettingText('ai_agnes_thinking_always_on', '0')

const currentPreset = computed(() => PROVIDER_PRESETS.find((p) => p.id === selectedProvider.value) ?? null)
const currentProviderModels = computed(() => currentPreset.value?.models.filter((m) => m.name) ?? [])
const currentProviderPrivacy = computed(() => currentPreset.value?.privacy ?? '')
const currentModelMeta = computed(() => {
  const meta = findModelMeta(selectedProvider.value, model.value)
  if (!meta) return null
  return {
    ...meta,
    alwaysOn: meta.thinking === 'always_on',
    supported: meta.thinking === 'supported' || meta.thinking === 'always_on',
  }
})

const thinkingEffortOptions = computed(() => currentModelMeta.value?.efforts ?? [])

const thinkingHint = computed(() => {
  const meta = currentModelMeta.value
  if (!meta) return '按模型元数据自动决定'
  if (meta.alwaysOn) return '该模型始终思考，无法关闭；仅可调档位'
  if (!meta.supported) return '该模型未声明思考能力，不注入思考参数'
  return 'auto 按模型推荐开启；可手动改为始终开启或关闭'
})

/** 选中服务商：自动填 Base URL 与推荐模型，写入思考元数据，并高亮 Key 框 */
function onProviderChange(): void {
  const preset = currentPreset.value
  if (!preset) {
    thinkingFamily.value = 'none'
    thinkingAlwaysOn.value = '0'
    thinkingEffort.value = ''
    return
  }
  baseUrl.value = preset.baseUrl
  baseUrl.flush()
  if (preset.defaultModel) {
    model.value = preset.defaultModel
    model.flush()
    applyReasoningMeta()
  }
  keyHighlight.value = true
  if (highlightTimer) clearTimeout(highlightTimer)
  highlightTimer = setTimeout(() => { keyHighlight.value = false }, 2500)
}

/** 模型改动或选定：按模型条目元数据刷新思考参数族/档位/always_on */
function onModelChange(): void {
  model.flush()
  applyReasoningMeta()
}

function applyReasoningMeta(): void {
  const meta = findModelMeta(selectedProvider.value, model.value)
  if (!meta) {
    thinkingFamily.value = 'none'
    thinkingAlwaysOn.value = '0'
    thinkingEffort.value = ''
    return
  }
  thinkingFamily.value = meta.family
  thinkingAlwaysOn.value = meta.thinking === 'always_on' ? '1' : '0'
  thinkingEffort.value = meta.defaultEffort ?? ''
  if (meta.thinking === 'always_on' && thinking.value === 'off') {
    thinking.value = 'auto'
  }
}

function onThinkingChange(): void {
  if (currentModelMeta.value?.alwaysOn && thinking.value === 'off') {
    thinking.value = 'auto'
  }
}

/** 打开设置时按已保存的 URL 反推当前服务商，避免预设下拉显示为空 */
function syncProviderFromUrl(): void {
  const url = baseUrl.value.trim().replace(/\/+$/, '')
  if (!url) return
  const matched = PROVIDER_PRESETS.find((p) => p.baseUrl && p.baseUrl.replace(/\/+$/, '') === url)
  if (matched) selectedProvider.value = matched.id
}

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
const challengerListId = 'ai-challenger-model-list'
const challengerProvider = ref('')
const challengerThinking = useSettingChoice('ai_challenger_thinking', 'auto')
const challengerThinkingEffort = useSettingText('ai_challenger_thinking_effort', '')
const challengerThinkingFamily = useSettingText('ai_challenger_thinking_family', 'none')
const challengerThinkingAlwaysOn = useSettingText('ai_challenger_thinking_always_on', '0')

const challengerModels = computed(
  () => PROVIDER_PRESETS.find((p) => p.id === challengerProvider.value)?.models.filter((m) => m.name) ?? []
)

function applyChallengerReasoningMeta(): void {
  const meta = findModelMeta(challengerProvider.value, challengerModel.value)
  if (!meta) {
    challengerThinkingFamily.value = 'none'
    challengerThinkingAlwaysOn.value = '0'
    challengerThinkingEffort.value = ''
    return
  }
  challengerThinkingFamily.value = meta.family
  challengerThinkingAlwaysOn.value = meta.thinking === 'always_on' ? '1' : '0'
  challengerThinkingEffort.value = meta.defaultEffort ?? ''
  if (meta.thinking === 'always_on' && challengerThinking.value === 'off') {
    challengerThinking.value = 'auto'
  }
}

function onChallengerProviderChange(): void {
  const preset = PROVIDER_PRESETS.find((p) => p.id === challengerProvider.value)
  if (!preset) return
  challengerUrl.value = preset.baseUrl
  challengerUrl.flush()
  if (preset.defaultModel) {
    challengerModel.value = preset.defaultModel
    challengerModel.flush()
    applyChallengerReasoningMeta()
  }
}

function onChallengerModelChange(): void {
  challengerModel.flush()
  applyChallengerReasoningMeta()
}

function syncChallengerProviderFromUrl(): void {
  const url = challengerUrl.value.trim().replace(/\/+$/, '')
  if (!url) return
  const matched = PROVIDER_PRESETS.find((p) => p.baseUrl && p.baseUrl.replace(/\/+$/, '') === url)
  if (matched) challengerProvider.value = matched.id
}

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

onMounted(() => {
  syncProviderFromUrl()
  syncChallengerProviderFromUrl()
  loadUsage()
})
</script>
