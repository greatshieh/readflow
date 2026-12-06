<template>
  <div class="s-pane">
    <!-- ── 外观 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">外观</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">主题</div>
            <div class="srow-desc">选「跟随系统」时随系统明暗自动切换</div>
          </div>
          <div class="srow-ctl">
            <ThemePreview v-model="theme" />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">界面字号</div>
            <div class="srow-desc">缩放侧边栏、列表与弹窗，正文不受影响</div>
          </div>
          <div class="srow-ctl">
            <SegmentedControl v-model="uiFontSize" :options="uiFontSizeOptions" label="界面字号" />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 阅读 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">阅读</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">正文字号</div>
            <div class="srow-desc">只作用于文章正文与摘要</div>
          </div>
          <div class="srow-ctl">
            <SegmentedControl v-model="fontSize" :options="fontSizeOptions" label="正文字号" />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 通知 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">通知</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">系统通知</div>
            <div class="srow-desc">后台刷新到新文章时提醒，正在阅读时不打扰</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="notifyEnabled" label="系统通知" />
          </div>
        </div>
        <!-- 事件预警与价格预警刻意分列：两者看的东西不同（新闻 vs 价格），
             用户完全可能白天盯盘时关掉价格重复提醒、但希望新闻照常通知 -->
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">事件预警</div>
            <div class="srow-desc">关注实体出现重大事件（强利好 / 强利空）时推送</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="eventAlertEnabled" label="事件预警" />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">价格预警</div>
            <div class="srow-desc">在行情面板设定阈值后，突破时提醒（同一标的 2 小时内只提醒一次）</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="priceAlertEnabled" label="价格预警" />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">复盘提醒</div>
            <div class="srow-desc">每周检查一次到期判据，有需要复查的才发一条汇总</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="reviewReminderEnabled" label="复盘提醒" />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 网络 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">网络</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">RSSHub 实例</div>
            <div class="srow-desc">添加订阅时自动拼接此前缀，可直接输入 /twitter/user/xxx 这类路由</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="rsshubUrl.value"
              placeholder="https://rsshub.app"
              @blur="rsshubUrl.flush()"
            />
          </div>
        </div>
        <!-- 代理必须做成应用内设置：桌面端读不到系统代理，reqwest 只认 HTTP_PROXY 这类
             环境变量，而从图标启动的应用连环境变量都继承不到 -->
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">网络代理</div>
            <div class="srow-desc">
              留空为直连（不使用系统代理）；支持 http:// 与 socks5://，本机地址始终直连
            </div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="proxyUrl.value"
              placeholder="http://127.0.0.1:7890"
              @blur="proxyUrl.flush()"
            />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 金融数据源 ─────────────────────────────────────────────────────
         2026-12 版本行情降权：这一版聚焦信息收集 / 整理 / 输出，行情与预警
         留到下一版。配置项保留（已配置的用户数据不丢），但不再挂在主界面上。 -->
    <section class="s-section">
      <div class="s-section-head">
        金融数据源
        <span class="s-section-badge">下一版启用</span>
      </div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">
              Tushare Token
              <span class="row-status" :class="{ 'is-set': hasTushare }">
                {{ hasTushare ? '已配置' : '未配置' }}
              </span>
            </div>
            <div class="srow-desc">历史走势与财务快照所需；新浪行情无需任何配置</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              type="password"
              v-model="tushareToken.value"
              placeholder="粘贴 token"
              autocomplete="off"
              @blur="tushareToken.flush()"
            />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">
              东财 API Key
              <span class="row-status" :class="{ 'is-set': hasEmKey }">
                {{ hasEmKey ? '已配置' : '未配置' }}
              </span>
            </div>
            <div class="srow-desc">财报日历与深度数据所需；凭据仅存本机</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              type="password"
              v-model="emApiKey.value"
              placeholder="粘贴 apikey"
              autocomplete="off"
              @blur="emApiKey.flush()"
            />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 后台与启动 ───────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">后台与启动</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">刷新频率</div>
            <div class="srow-desc">后台自动抓取订阅源的间隔，下次启动生效</div>
          </div>
          <div class="srow-ctl">
            <div class="ctl-w">
              <AppSelect v-model="refreshInterval" :options="refreshOptions" />
            </div>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">关闭到托盘</div>
            <div class="srow-desc">点关闭按钮只隐藏窗口，后台继续刷新；退出走托盘菜单</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="closeToTray" label="关闭到托盘" />
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">启动页面</div>
            <div class="srow-desc">跨天首次打开进首页，同一天回来接着上次——首页的意义是每天重新规划一次</div>
          </div>
          <div class="srow-ctl">
            <div class="ctl-w">
              <AppSelect v-model="startupPage" :options="startupOptions" />
            </div>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">按来源自动分组</div>
            <div class="srow-desc">新增订阅自动归入同来源（同域名 / 同平台）的分组</div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="autoGroup" label="按来源自动分组" />
          </div>
        </div>
        <!-- 一次性动作跟在所属设置行下方（灰底条），与"持续生效的开关"区分开 -->
        <div class="s-actions">
          <button class="btn btn-default" :disabled="grouping" @click="handleAutoGroup">
            {{ grouping ? '整理中…' : '立即整理存量订阅源' }}
          </button>
          <span class="action-hint">{{ autoGroupMsg }}</span>
        </div>
      </div>
    </section>

    <!-- ── 存储 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">存储</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">文章保留</div>
            <div class="srow-desc">超过天数的旧文章自动清理（收藏始终保留），每日凌晨 3 点执行</div>
          </div>
          <div class="srow-ctl">
            <div class="ctl-w">
              <AppSelect v-model="retentionDays" :options="retentionOptions" />
            </div>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">未读文章保留</div>
            <div class="srow-desc">未读文章单独设置保留期；收藏与被报告引用的文章始终保留</div>
          </div>
          <div class="srow-ctl">
            <div class="ctl-w">
              <AppSelect v-model="unreadRetentionDays" :options="unreadRetentionOptions" />
            </div>
          </div>
        </div>
        <div class="s-actions">
          <button class="btn btn-default" @click="handleCleanup">立即清理旧文章</button>
          <span class="action-hint">{{ cleanupMsg }}</span>
        </div>
      </div>
    </section>

    <!-- ── 事件类型 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">事件类型</div>
      <div class="s-card">
        <div class="srow srow--stack">
          <div class="srow-info">
            <div class="srow-title">跟踪领域</div>
            <div class="srow-desc">
              勾选需要跟踪的领域（可多选取并集）；一个都不选且没有自定义类型时，AI 将跳过事件识别
            </div>
            <p class="event-type-warn" v-if="eventTypesStore.enabledDomains.length === 0 && eventTypesStore.customTypes.length === 0">
              当前没有启用任何领域，也没有自定义类型：AI 抽取不会识别任何事件
            </p>
          </div>
          <div class="domain-chips">
            <button
              v-for="opt in domainOptions"
              :key="opt.key"
              type="button"
              class="domain-chip"
              :class="{ active: eventTypesStore.enabledDomains.includes(opt.key) }"
              @click="toggleDomain(opt.key)"
            >
              {{ opt.label }}
              <span class="domain-count">{{ opt.count }}</span>
            </button>
          </div>
        </div>
        <div class="srow srow--stack">
          <div class="srow-info">
            <div class="srow-title">自定义类型</div>
            <div class="srow-desc">覆盖预设领域之外的场景，格式「中文标签 / 英文 value」</div>
          </div>
          <div class="custom-type-add">
            <input
              class="s-input"
              v-model="newCustomType"
              placeholder="如：开源发布 / release"
              @keyup.enter="handleAddCustomType"
            />
            <button class="btn btn-default" :disabled="!newCustomType.trim()" @click="handleAddCustomType">
              添加
            </button>
          </div>
          <div class="custom-type-list" v-if="eventTypesStore.customTypes.length">
            <span v-for="t in eventTypesStore.customTypes" :key="t.id" class="custom-type-tag">
              {{ t.label || t.value }}
              <button
                type="button"
                class="tag-remove"
                :title="'删除 ' + (t.label || t.value)"
                @click="handleRemoveCustomType(t.id)"
              >×</button>
            </span>
          </div>
          <p class="srow-desc" v-else>暂无自定义类型</p>
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 设置 · 常规 tab
 *
 * # 职责
 * 主题 / 界面与正文字号 / 网络（RSSHub、代理）/ 金融数据源凭据 / 通知四项开关 /
 * 后台与启动 / 文章保留策略 / 事件类型。
 *
 * # 保存模型（2026-12-01 改版）
 * 每个控件都是「真值在 settings 表」的视图：绑定由 `useSettingField` 提供，
 * 值一变就单键落库，不存在本地暂存与批量提交。因此本组件没有 `save()`，
 * 也不再监听 open 回填——切进来时直接读 store 缓存。
 *
 * 唯一的"非即时"是文本输入：防抖 500ms 落库、失焦立即提交；代理与两个 token
 * 更进一步，只在失焦/离开时提交（`lazy`），否则半截地址会触发后端校验报错。
 *
 * # 外观类设置为何要 watch
 * 主题与两个字号落库后需要立刻反映到 DOM（data-theme / --ui-zoom / --reading-scale）。
 * `applyAppearance` 是启动时与这里的共同入口；它在 store 缓存更新后才读到新值，
 * 所以 watch 的对象是绑定字段（其 get 读缓存）而不是本地 ref。
 */
import { computed, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useSettingsStore } from '@/stores/settings'
import { useFeedsStore } from '@/stores/feeds'
import { useModalStore } from '@/stores/modal'
import { useEventTypesStore } from '@/stores/eventTypes'
import { applyAppearance } from '@/utils/appearance'
import { PRESET_DOMAIN_LABELS, PRESET_EVENT_TYPES } from '@/utils/eventTypeLabels'
import { useSettingChoice, useSettingFlag, useSettingText } from '@/composables/useSettingField'
import AppSelect, { type SelectOption } from './AppSelect.vue'
import AppSwitch from './AppSwitch.vue'
import SegmentedControl from './SegmentedControl.vue'
import ThemePreview from './ThemePreview.vue'

/** 设置 store 实例：读写后端 settings 表 */
const settingsStore = useSettingsStore()
/** 订阅源 store 实例：「立即整理存量订阅源」按钮需要调它的 autoGroupBySource */
const feedsStore = useFeedsStore()
/** 全局弹窗 store 实例 */
const modalStore = useModalStore()
/** 事件类型 store 实例：预设领域启用状态 + 自定义类型 */
const eventTypesStore = useEventTypesStore()

// ─── 外观与阅读 ─────────────────────────────────────────────────────────────
/** 主题：light / dark / system */
const theme = useSettingChoice('theme', 'light')
/** 界面字号档位（应用级 zoom 缩放） */
const uiFontSize = useSettingChoice('ui_font_size', 'medium')
/** 正文字号档位（仅阅读区） */
const fontSize = useSettingChoice('font_size', 'medium')

/** 界面字号分段项（4 档，全部平铺比下拉少一次点击） */
const uiFontSizeOptions = [
  { value: 'small', label: '小' },
  { value: 'medium', label: '标准' },
  { value: 'large', label: '大' },
  { value: 'xlarge', label: '特大' },
]
/** 正文字号分段项 */
const fontSizeOptions = [
  { value: 'small', label: '小' },
  { value: 'medium', label: '中' },
  { value: 'large', label: '大' },
  { value: 'xlarge', label: '特大' },
]

// 外观三项落库后立刻生效（主题 / zoom / 阅读缩放）
watch([theme, uiFontSize, fontSize], () => applyAppearance(settingsStore))

// ─── 通知 ───────────────────────────────────────────────────────────────────
/** 四项通知开关：缺省开启，只有显式存过 "0" 才算关闭（与 Rust 侧判据一致） */
const notifyEnabled = useSettingFlag('notify_enabled', true)
const eventAlertEnabled = useSettingFlag('event_alert_enabled', true)
const priceAlertEnabled = useSettingFlag('price_alert_enabled', true)
const reviewReminderEnabled = useSettingFlag('thesis_review_reminder_enabled', true)

// ─── 网络 ───────────────────────────────────────────────────────────────────
/** RSSHub 实例地址：去尾部斜杠，避免拼路由时出现双斜杠 */
const rsshubUrl = useSettingText('rsshub_base_url', 'https://rsshub.app', {
  normalize: (v) => v.trim().replace(/\/+$/, ''),
})
/**
 * 网络代理（lazy：只在失焦 / 关闭面板时提交）
 *
 * 后端会校验协议并归一化（补 http://）。若边输入边提交，"http://1" 这种中间态
 * 会被判为非法地址，底栏一路红字——错的是提交时机，不是地址本身。
 */
const proxyUrl = useSettingText('proxy_url', '', { lazy: true })

// ─── 金融数据源 ─────────────────────────────────────────────────────────────
/** Tushare / 东财凭据（lazy：密钥的中间态没有落库价值） */
const tushareToken = useSettingText('tushare_token', '', { lazy: true })
const emApiKey = useSettingText('emapi_key', '', { lazy: true })

/** 凭据是否已配置（读 store 缓存，打字过程中不会翻转） */
const hasTushare = computed(() => (settingsStore.getSetting('tushare_token') ?? '').trim().length > 0)
const hasEmKey = computed(() => (settingsStore.getSetting('emapi_key') ?? '').trim().length > 0)

// ─── 后台与启动 ─────────────────────────────────────────────────────────────
/** 刷新间隔（分钟数字符串，与后端调度器取值一致） */
const refreshInterval = useSettingChoice('refresh_interval_minutes', '60')
/** 关闭到托盘 / 按来源自动分组：缺省开启 */
const closeToTray = useSettingFlag('close_to_tray', true)
const autoGroup = useSettingFlag('auto_group_by_source', true)

/**
 * 启动页面：auto（跨天进首页，推荐）/ home（每次首页）/ last（每次恢复上次）
 *
 * 判据在 `uiStore.applyStartup`，这里只负责存偏好。默认 auto 是唯一同时
 * 保住"每天都重新规划"和"同日连续阅读"两件事的选项。
 */
const startupPage = useSettingChoice('startup_page', 'auto')
const startupOptions = [
  { value: 'auto', label: '跨天进首页（推荐）' },
  { value: 'home', label: '每次进首页' },
  { value: 'last', label: '每次恢复上次' },
]

/** 存量整理是否正在执行（防重复点击 + 按钮忙碌文案） */
const grouping = ref(false)
/** 存量整理的结果反馈（动作结果，不是保存状态） */
const autoGroupMsg = ref('')

// ─── 存储 ───────────────────────────────────────────────────────────────────
/** 保留天数（字符串数字，'0' = 永久保留）与未读保留天数 */
const retentionDays = useSettingChoice('article_retention_days', '30')
const unreadRetentionDays = useSettingChoice('article_retention_unread_days', '180')
/** 立即清理操作的反馈 */
const cleanupMsg = ref('')

// ─── 事件类型 ───────────────────────────────────────────────────────────────
/** 新增自定义类型的输入框内容 */
const newCustomType = ref('')

/** 预设领域选项（key / 中文名 / 含事件类型数），与后端 PRESET_DOMAINS 同源 */
const domainOptions = computed(() =>
  Object.entries(PRESET_DOMAIN_LABELS).map(([key, label]) => ({
    key,
    label,
    count: (PRESET_EVENT_TYPES[key] || []).length,
  })),
)

/** 刷新频率选项（值为分钟数字符串，7 项超出平铺预算，仍用下拉） */
const refreshOptions: SelectOption[] = [
  { value: '15', label: '每 15 分钟' },
  { value: '30', label: '每 30 分钟' },
  { value: '60', label: '每小时' },
  { value: '180', label: '每 3 小时' },
  { value: '360', label: '每 6 小时' },
  { value: '720', label: '每 12 小时' },
  { value: '1440', label: '每天' },
]
/** 文章保留天数选项（'0' = 永久保留） */
const retentionOptions: SelectOption[] = [
  { value: '7', label: '保留 7 天' },
  { value: '30', label: '保留 30 天' },
  { value: '90', label: '保留 90 天' },
  { value: '180', label: '保留 180 天' },
  { value: '0', label: '永久保留' },
]
/** 未读文章保留天数选项：比已读长，且保留「永久」这一档 */
const unreadRetentionOptions: SelectOption[] = [
  { value: '30', label: '保留 30 天' },
  { value: '90', label: '保留 90 天' },
  { value: '180', label: '保留 180 天' },
  { value: '365', label: '保留 365 天' },
  { value: '0', label: '永久保留' },
]

// 挂载即加载自定义类型（切回本 tab 时组件重建，等价于"每次打开刷新一次"）
onMounted(() => {
  void eventTypesStore.loadAll()
})

/**
 * 切换某个预设领域的启用状态（即改即存）
 *
 * 写库走 eventTypesStore.saveEnabledDomains：它同时更新 store 缓存与 settings 表，
 * 保证时间线 / 告警规则等消费方立刻看到新的枚举。
 *
 * @param key - 领域 key（business / academic / policy / finance）
 * @returns 无返回值；失败时回读一次以撤销本地乐观更新
 */
function toggleDomain(key: string) {
  const current = eventTypesStore.enabledDomains
  const next = current.includes(key) ? current.filter((k) => k !== key) : [...current, key]
  void eventTypesStore.saveEnabledDomains(next).catch(() => {
    // 写库失败：store 已乐观更新，回读一次让 chip 回到真实状态
    eventTypesStore.loadEnabledDomains()
  })
}

/**
 * 新增自定义事件类型
 *
 * 输入支持「中文标签 / 英文 value」（以 " / " 分隔，末尾为落库 value），也兼容纯 value。
 *
 * @returns 无返回值；失败弹窗提示
 */
async function handleAddCustomType() {
  const raw = newCustomType.value.trim()
  if (!raw) return
  const sep = raw.lastIndexOf(' / ')
  let value = raw
  let label = ''
  if (sep !== -1) {
    label = raw.slice(0, sep).trim()
    value = raw.slice(sep + 3).trim()
  }
  try {
    await eventTypesStore.addCustomType(value, label || undefined)
    newCustomType.value = ''
  } catch (e) {
    void modalStore.showAlert({
      title: '添加失败',
      message: e instanceof Error ? e.message : String(e),
    })
  }
}

/**
 * 删除自定义事件类型（按主键）
 *
 * @param id - 自定义类型主键
 * @returns 无返回值；失败弹窗提示
 */
async function handleRemoveCustomType(id: number) {
  try {
    await eventTypesStore.removeCustomType(id)
  } catch (e) {
    void modalStore.showAlert({
      title: '删除失败',
      message: e instanceof Error ? e.message : String(e),
    })
  }
}

/**
 * 立即整理存量订阅源（按来源自动分组）
 *
 * 后端扫描全部订阅源，把指向同一来源且数量达到 2 个的**未分类**源归入同名分组；
 * 已手工归组的源不受影响，可重复执行。结果与错误都内联提示，不打断浏览。
 *
 * @returns 无返回值；副作用为后端可能新建分组并归入若干源，随后重载 folders 与 feeds
 */
async function handleAutoGroup() {
  if (grouping.value) return
  grouping.value = true
  autoGroupMsg.value = ''
  try {
    const result = await feedsStore.autoGroupBySource()
    if (result.created_folders === 0 && result.moved_feeds === 0) {
      autoGroupMsg.value = '没有可整理的分组：同来源的未分类源不足 2 个'
    } else {
      const names = result.group_names.length ? `（${result.group_names.join('、')}）` : ''
      autoGroupMsg.value = `新建 ${result.created_folders} 个分组，归入 ${result.moved_feeds} 个订阅源${names}`
    }
  } catch (e) {
    autoGroupMsg.value = `整理失败：${e instanceof Error ? e.message : String(e)}`
  } finally {
    grouping.value = false
  }
}

/**
 * 立即按当前保留策略清理旧文章
 *
 * 已读 / 未读两个保留天数直接取当前设置值（已即改即存，无需先保存）。
 * 被报告或档案引用的文章由后端豁免，前端不必传。
 *
 * @returns 无返回值；成功提示本次清理条数，失败提示原因
 */
async function handleCleanup() {
  cleanupMsg.value = ''
  try {
    const deleted = await invoke<number>('db_cleanup', {
      readDays: Number(retentionDays.value) || 0,
      unreadDays: Number(unreadRetentionDays.value) || 0,
    })
    cleanupMsg.value = deleted > 0 ? `已清理 ${deleted} 篇旧文章` : '没有符合清理条件的旧文章'
  } catch (err) {
    cleanupMsg.value = '清理失败：' + (err instanceof Error ? err.message : String(err))
  }
}
</script>

<style scoped>
/* 行式布局原语（.s-pane / .s-section / .s-card / .srow / .s-input / .row-status 等）
   在 styles.css，被六个 tab 共用。这里只放本 tab 独有的两块：
   动作条结果提示与事件类型 chips。 */

/* 动作条右侧的结果提示：与按钮同行，避免多出一行把卡片撑高 */
.action-hint {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  min-width: 0;
  overflow-wrap: anywhere;
}

/* 下拉容器：与输入框同宽（236），否则 AppSelect 会撑满整个控件区 */
.ctl-w { width: 236px; }

/* 事件类型分类：预设领域多选 chips */
.domain-chips { display: flex; flex-wrap: wrap; gap: var(--sp-2); }
.domain-chip {
  display: inline-flex; align-items: center; gap: var(--sp-1);
  padding: var(--sp-1) var(--sp-2);
  border: 1px solid var(--border); border-radius: 999px;
  background: var(--surface); color: var(--text-secondary);
  font-size: var(--fs-modal-label); cursor: pointer;
  transition: border-color var(--m-state) var(--m-ease-out),
    background var(--m-state) var(--m-ease-out),
    color var(--m-state) var(--m-ease-out),
    box-shadow var(--m-state) var(--m-ease-out);
}
.domain-chip:hover { border-color: var(--primary); color: var(--text-primary); }
.domain-chip.active {
  border-color: var(--primary); color: var(--text-primary);
  background: color-mix(in srgb, var(--primary) 12%, var(--surface));
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--primary) 22%, transparent);
}
/* 计数角标：紧跟 chip 文字，行高由 chip 的 align-items 决定 */
.domain-count {
  font-size: var(--fs-modal-meta); color: var(--text-tertiary);
  background: var(--fill); border-radius: 999px;
  padding: 0 var(--sp-1); min-width: 18px; text-align: center;
}
.domain-chip.active .domain-count {
  color: var(--primary-text);
  background: color-mix(in srgb, var(--primary) 16%, transparent);
}

/* 自定义类型增删 */
.custom-type-add { display: flex; gap: var(--sp-2); }
.custom-type-add .s-input { flex: 1; }
.custom-type-list { display: flex; flex-wrap: wrap; gap: var(--sp-2); }
.custom-type-tag {
  display: inline-flex; align-items: center; gap: var(--sp-1);
  padding: var(--sp-1) var(--sp-2); border-radius: 999px;
  background: var(--fill); color: var(--text-primary);
  font-size: var(--fs-modal-label); border: 1px solid var(--border);
}
/* 命中区取 24×24（WCAG 2.5.8 下限）而不是 32：本行还含标签文字，
   撑到 32 会把 chip 自身拉高 */
.tag-remove {
  border: none; background: transparent; cursor: pointer;
  color: var(--text-tertiary); font-size: var(--fs-xl); line-height: 1;
  min-width: 24px; min-height: 24px;
  display: grid; place-items: center;
  padding: 0; border-radius: 50%;
  transition: color var(--m-tap) var(--m-ease-out),
    background var(--m-tap) var(--m-ease-out);
}
.tag-remove:hover {
  color: var(--danger-text);
  background: color-mix(in srgb, var(--danger) 12%, transparent);
}

/* 一个领域都没启用的提示：这是要读的句子，用正文档而不是 meta 脚注档 */
.event-type-warn {
  margin-top: var(--sp-1);
  font-size: var(--fs-modal-label); line-height: var(--lh-modal-label);
  color: var(--warning-text);
}
</style>
