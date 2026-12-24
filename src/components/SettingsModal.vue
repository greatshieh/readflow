<template>
  <!-- 设置模态层：open 为 true 时显示；Esc 与焦点陷阱由 BaseModal 提供。
       本组件只是外壳：左列（标题 + 分组 tab）+ 右列（栏头 + 内容滚动区 + 底栏），
       六个 tab 各自独立成组件。 -->
  <!-- layout="side"：固定高度弹窗（BaseModal 提供），内部排成「左 tab 列 + 右内容列」，
       切 tab 时弹窗高度不再跳变。
       close-on-overlay=false：设置是长页面，面板四周留白只有 7vh，点偏一像素就整层关掉。
       出口只留 Esc 与右上角 ✕（见 BaseModal 注释）。 -->
  <BaseModal :open="open" title="设置" layout="side" :close-on-overlay="false" @close="close">
    <!-- 左列：面板名 + 分三组的纵排 tab -->
    <aside class="side-nav">
      <div class="side-head">
        <h3>设置</h3>
      </div>

      <!-- 六个 tab 分三组：外观与阅读 / 集成 / 系统。
           分组不是为了好看——六条并列时用户要在"AI 设置"和"自动化"之间做一次
           语义排序，分组把这层排序工作从用户转移到界面。 -->
      <nav class="side-tabs">
        <template v-for="group in NAV_GROUPS" :key="group.title">
          <div class="side-group">{{ group.title }}</div>
          <button
            v-for="item in group.items"
            :key="item.key"
            type="button"
            class="side-tab"
            :class="{ active: tab === item.key }"
            :aria-current="tab === item.key ? 'page' : undefined"
            @click="tab = item.key"
          >
            <!-- 图标随激活态由 1.6 提到 1.9：13px 渲染尺寸下 1.6 在浅底上偏虚，
                 而激活项需要比未激活项更"实"（尺寸不变，靠线宽区分） -->
            <component :is="item.icon" class="side-icon" />
            <span>{{ item.label }}</span>
          </button>
        </template>
      </nav>
    </aside>

    <!-- 右列：固定栏头 + 滚动内容区 + 固定底栏 -->
    <div class="side-main">
      <!-- 栏头：当前 tab 名 + 一句职责说明。副描述替代了原先"左列标题 / 右列名字"
           的重复信息——它告诉用户"这个 tab 到底管什么"，而不只是再念一遍名字。 -->
      <div class="m-titlebar">
        <div class="m-titlebar-main">
          <span class="m-titlebar-title">{{ current.label }}</span>
          <span class="m-titlebar-desc">{{ current.desc }}</span>
        </div>
        <button class="btn btn-icon btn-quiet" @click="close" aria-label="关闭" title="关闭">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <line x1="18" y1="6" x2="6" y2="18"></line>
            <line x1="6" y1="6" x2="18" y2="18"></line>
          </svg>
        </button>
      </div>

      <!-- 各 tab 面板：v-if 链保证同一时刻只挂载一个。
           即改即存后，切 tab 不再丢改动——每个控件写库时就已提交，
           本组件的挂载/卸载只是视图的进出。 -->
      <div class="m-body">
        <SettingsGeneralTab v-if="tab === 'general'" />
        <SettingsAiTab v-else-if="tab === 'ai'" />
        <SettingsNotesTab v-else-if="tab === 'notes'" />
        <SettingsObsidianTab v-else-if="tab === 'obsidian'" />
        <SettingsAutomationTab v-else-if="tab === 'automation'" @switch-tab="tab = $event" />
        <SettingsCapabilitiesTab v-else-if="tab === 'capabilities'" />
        <SettingsDataTab v-else />
      </div>

      <!-- 底栏：左侧写入状态 + 右侧「完成」。
           没有「保存 / 取消」：每个控件变更已经落库，"保存"无事可做，
           "取消"更会误导（它并不能撤销已生效的改动）。 -->
      <div class="m-foot">
        <span
          class="sync-state"
          :class="syncClass"
          :title="syncTitle"
        >{{ syncText }}</span>
        <button class="btn btn-primary" @click="close">完成</button>
      </div>
    </div>
  </BaseModal>
</template>

<script setup lang="ts">
/**
 * 设置模态框（外壳）
 *
 * # 职责
 * 只负责模态壳、左列分组导航、栏头与底栏的写入状态；六个 tab 的实现分别在
 * `SettingsGeneralTab` / `SettingsAiTab` / `SettingsNotesTab` / `SettingsObsidianTab` /
 * `SettingsAutomationTab` / `SettingsDataTab`。所有写操作都通过各 tab 里的
 * `useSettingField` → settingsStore → Rust settings 表，符合"前端不直连、
 * 数据集中在后端"的架构规则。
 *
 * # 为什么没有保存按钮（2026-12-01 改版）
 * 旧模型是「本地 ref + 底部保存」：切 tab 会重新挂载组件、未保存的改动静默蒸发，
 * 且保存是"把所有字段全量重写一遍"，会覆盖别处刚改过的值。现在每个控件变更即时
 * 落库（单键 upsert），底栏只反映写入状态。这也让"完成"成为一个纯关闭动作，
 * 不存在"关掉前忘了保存"这种失败模式。
 *
 * # Props / Emits
 * - props.open：控制模态显示（v-model:open）
 * - emits.close：请求关闭模态（由父组件置 open=false）
 */

import { computed, ref, watch } from 'vue'
import BaseModal from './BaseModal.vue'
import SettingsGeneralTab from './SettingsGeneralTab.vue'
import SettingsAiTab from './SettingsAiTab.vue'
import SettingsNotesTab from './SettingsNotesTab.vue'
import SettingsObsidianTab from './SettingsObsidianTab.vue'
import SettingsAutomationTab from './SettingsAutomationTab.vue'
import SettingsDataTab from './SettingsDataTab.vue'
import SettingsCapabilitiesTab from './SettingsCapabilitiesTab.vue'
import { useSettingsStore } from '@/stores/settings'
import IconSliders from '~icons/lucide/sliders-horizontal'
import IconSparkles from '~icons/lucide/sparkles'
import IconDiamond from '~icons/lucide/diamond'
import IconNotebookPen from '~icons/lucide/notebook-pen'
import IconZap from '~icons/lucide/zap'
import IconDatabase from '~icons/lucide/database'
import IconPlug from '~icons/lucide/plug'

/** tab 键（与模板里的 v-if 链一一对应） */
type TabKey = 'general' | 'ai' | 'notes' | 'obsidian' | 'automation' | 'capabilities' | 'data'

const props = defineProps<{ open: boolean }>()
/** 关闭事件：父组件据此把 open 置为 false */
const emit = defineEmits<{ close: [] }>()

const settingsStore = useSettingsStore()

/** 当前激活的 tab：默认「常规」（主题 / 字号 / 网络等最常访问） */
const tab = ref<TabKey>('general')

/**
 * 左列导航结构
 *
 * `desc` 会显示在右列栏头，用来回答"这个 tab 管什么"——
 * 只写名字的话，"AI 设置"与"自动化"在用户心里是同义词（都跟 AI 有关）。
 */
const NAV_GROUPS: {
  title: string
  items: { key: TabKey; label: string; desc: string; icon: unknown }[]
}[] = [
  {
    title: '外观与阅读',
    items: [
      {
        key: 'general',
        label: '常规',
        desc: '主题、字号与网络',
        icon: IconSliders,
      },
    ],
  },
  {
    title: '集成',
    items: [
      {
        key: 'ai',
        label: 'AI 设置',
        desc: '模型与密钥',
        icon: IconSparkles,
      },
      {
        key: 'notes',
        label: '笔记',
        desc: '本地 Markdown 目录',
        icon: IconNotebookPen,
      },
      {
        key: 'obsidian',
        label: 'Obsidian',
        desc: '导出到本地仓库',
        icon: IconDiamond,
      },
      {
        key: 'capabilities',
        label: '外部能力',
        desc: 'MCP 与本地 Skills',
        icon: IconPlug,
      },
    ],
  },
  {
    title: '系统',
    items: [
      {
        key: 'automation',
        label: '自动化',
        desc: '定时提取与报告',
        icon: IconZap,
      },
      {
        key: 'data',
        label: '数据',
        desc: '备份、恢复与导入',
        icon: IconDatabase,
      },
    ],
  },
]

/** 当前 tab 的元信息（栏头用） */
const current = computed(() => {
  for (const group of NAV_GROUPS) {
    const hit = group.items.find((item) => item.key === tab.value)
    if (hit) return hit
  }
  return NAV_GROUPS[0].items[0]
})

/* ── 底栏写入状态
   三态优先：写入中 > 失败 > 已保存 > 缺省。失败优先于"已保存"，
   因为 user 需要看到的是"有一项没写进去"，而不是"刚才某项写成功了"。 */
const syncText = computed(() => {
  if (settingsStore.pendingWrites > 0) return '保存中…'
  if (settingsStore.lastError) return `保存失败：${settingsStore.lastError}`
  if (settingsStore.lastSavedAt > 0) return '已保存'
  return '更改会自动保存'
})
/** 状态色（见 styles.css 的 .sync-state 变体） */
const syncClass = computed(() => {
  if (settingsStore.pendingWrites > 0) return 'is-saving'
  if (settingsStore.lastError) return 'is-error'
  if (settingsStore.lastSavedAt > 0) return 'is-saved'
  return ''
})
/** 失败时把完整原因放进 title：底栏一行放不下后端返回的长句 */
const syncTitle = computed(() => (settingsStore.lastError ? settingsStore.lastError : ''))

// 每次打开都清空上次留下的"已保存 / 失败"，否则新一次打开会显示旧状态
watch(
  () => props.open,
  (open) => {
    if (open) settingsStore.resetSyncState()
  }
)

function close() {
  emit('close')
}
</script>

<style scoped>
/* ===== 弹窗外壳（遮罩与面板由 BaseModal 的 layout="side" 提供，这里只负责双列排版） ===== */

/* 左列：标题 + 分组 tab。168px 而非原 148px——加了 13px 图标与 8px 间距后，
   148 会让"AI 设置"紧贴右边界。 */
.side-nav {
  width: 168px;
  flex-shrink: 0;
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  /* 左列比右列压深一档：设置面板是"导航 + 内容"，两层同色会让分栏边界只剩一条线 */
  background: var(--surface-muted);
}
.side-head {
  padding: var(--sp-35) var(--sp-4) var(--sp-2);
  display: flex;
  align-items: center;
}
.side-head h3 {
  margin: 0;
  font-size: var(--fs-modal-title);
  font-weight: 600;
  line-height: var(--lh-modal-title);
  color: var(--text-primary);
}

/* 纵排 tab：flex:1 + min-height:0 让页签列自己成为可滚区（放大界面字号后
   六个页签 + 分组标题可能超过面板高度，缺 min-height 时 flex 子项不收缩、
   overflow 不触发，最后一项会被裁掉且滚不到）。 */
.side-tabs {
  display: flex;
  flex: 1 1 auto;
  min-height: 0;
  flex-direction: column;
  gap: 1px;
  padding: 0 var(--sp-2) var(--sp-3);
  overflow-y: auto;
}
/* 分组标题：11px（meta）+ 加重字距。中文里"分组标签"靠字号与颜色区分，
   字距只加一点点（0.06em），否则"外观与阅读"五个字会散成五段 */
.side-group {
  padding: var(--sp-2) var(--sp-2) var(--sp-05);
  font-size: var(--fs-modal-meta);
  font-weight: 500;
  letter-spacing: 0.06em;
  color: var(--text-tertiary);
}
.side-group:first-child { padding-top: var(--sp-1); }

.side-tab {
  position: relative;
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  width: 100%;
  text-align: left;
  border: none;
  background: none;
  padding: var(--sp-15) var(--sp-2);
  font-size: var(--fs-modal-label);
  font-weight: 400;
  color: var(--text-secondary);
  cursor: pointer;
  border-radius: var(--r-md);
  font-family: inherit;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.side-tab:hover { background: var(--fill); color: var(--text-primary); }
/* 激活态三条线索：浅主色底 + 主色字 + 左侧 2px 竖条。
   只换底色在浅灰侧栏上对比不足（--primary-tint 仅比 --fill 深一点），
   竖条是"当前位置"最稳定的锚点。 */
.side-tab.active {
  background: var(--primary-tint);
  color: var(--primary-text);
  font-weight: 500;
}
.side-tab.active::before {
  content: '';
  position: absolute;
  left: 0;
  top: 50%;
  transform: translateY(-50%);
  width: 2px;
  height: 16px;
  border-radius: 1px;
  background: var(--primary);
}
.side-icon {
  width: 13px;
  height: 13px;
  flex-shrink: 0;
  /* 13px 渲染尺寸下 1.6 会发虚（lucide 按 24 画布设计，缩放比 0.54），
     未激活用 1.75、激活 1.9，保证两条线在浅底上都读得出来 */
  stroke-width: 1.75;
}
.side-tab.active .side-icon { stroke-width: 1.9; }

/* 右列：固定栏头 + 滚动内容区 + 固定底栏 */
.side-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
/* 栏头：左「tab 名 + 一句职责」，右关闭钮 */
.m-titlebar {
  height: 48px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-4);
  padding: 0 var(--sp-5);
  border-bottom: 1px solid var(--border);
}
.m-titlebar-main {
  display: flex;
  align-items: baseline;
  gap: var(--sp-2);
  min-width: 0;
}
.m-titlebar-title {
  font-size: var(--fs-modal-section);
  font-weight: 600;
  line-height: var(--lh-modal-section);
  color: var(--text-primary);
  flex-shrink: 0;
}
.m-titlebar-desc {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 主体：占满剩余高度并内部滚动。
   overscroll-behavior: contain 与其他弹窗的滚动区一致：滚到底不把滚动链
   传给背后的页面（弹窗背后是 overflow:hidden 的 .app，本来也不该动）。 */
.m-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  /* 恒定预留滚动条槽位：六个 tab 的内容长度差很多，从「常规」切到「数据」时
     滚动条消失会让整页卡片右边缘平移 6px。stable 让槽位常在，切 tab 不横跳。 */
  scrollbar-gutter: stable;
}

/* 底栏：左侧写入状态 + 右侧完成。状态文字限宽并省略——
   后端错误可能是一整句（"不支持的代理协议 ftp"），不该把按钮挤出去。 */
.m-foot {
  padding: var(--sp-15) var(--sp-5);
  border-top: 1px solid var(--border);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-4);
}
.m-foot .sync-state {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
