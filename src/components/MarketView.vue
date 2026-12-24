<template>
  <!-- 行情页：主屏形态的行情面板。
       左列是已关联证券代码的实体清单（market_list_linked_entities），
       右列复用实体仪表盘里的 MarketPanel——同一实体在两处看到同一份行情，
       实现只有一份。 -->
  <div class="market-view">
    <!-- 左列：标的清单 -->
    <aside class="mv-nav">
      <div class="mv-head">
        <h3>已关联标的</h3>
        <span class="mv-count">{{ entities.length }}</span>
      </div>
      <ul class="mv-list" role="list">
        <li v-for="item in entities" :key="item.entityId">
          <button
            class="mv-item"
            :class="{ active: item.entityId === selectedId }"
            type="button"
            @click="selectedId = item.entityId"
          >
            <span class="mv-name">{{ item.name }}</span>
            <span class="mv-symbol">{{ item.symbol }}</span>
          </button>
        </li>
      </ul>
      <!-- 空态：直接给出下一步出口，而不是一句"暂无数据"把人晾在原地 -->
      <div v-if="entities.length === 0 && !loading" class="mv-empty">
        <p>还没有实体关联证券代码</p>
        <button class="btn btn-primary" type="button" @click="gotoResearch">
          去研究工作台添加 →
        </button>
      </div>
    </aside>

    <!-- 右列：所选实体的行情面板（与实体仪表盘同一个组件） -->
    <section class="mv-main">
      <div v-if="selectedId === null" class="mv-placeholder">
        <p>在左侧选择一个标的查看行情</p>
      </div>
      <MarketPanel v-else :entity-id="selectedId" @toast="onPanelToast" />
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 行情页（主屏全屏形态）
 *
 * # 职责
 * 汇总展示所有已关联证券代码的实体，并复用 MarketPanel 渲染所选实体的
 * 快照 / 财务 / 日历 / 预警。此前行情只存在于实体仪表盘弹窗里——要看某只
 * 标的必须先想起它在哪个实体名下、再翻进弹窗，属于"藏了两层"的功能。
 * 现在它是 NavRail「行情」的一等公民视图。
 *
 * # 与实体仪表盘的关系
 * MarketPanel 是唯一实现（含价格预警），本页与仪表盘只差挂载位置。
 * 左列清单由后端 `market_list_linked_entities` 一次返回（每实体取最新代码，
 * 与面板实际展示的代码同口径），不逐个实体发 `market_get_state` 探测。
 *
 * # 提示的传播
 * MarketPanel 的 toast 事件原样向上抛，由 App.vue 的 ToastHost 统一展示——
 * 面板不做全局 UI（见 MarketPanel 文件头）。
 */
import { onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useUiStore } from '@/stores/ui'
import { useToastStore } from '@/stores/toast'
import MarketPanel from './MarketPanel.vue'

/** 左列数据行（与 Rust 侧 MarketLinkedEntity 同构，camelCase 序列化） */
interface LinkedEntity {
  entityId: number
  name: string
  symbol: string
}

const uiStore = useUiStore()
const toast = useToastStore()

/** 左列标的清单；null 表示尚未加载完成（与加载失败的空态区分开） */
const entities = ref<LinkedEntity[]>([])
const loading = ref(true)
/** 当前选中的实体 ID；null = 未选中（右列显示占位） */
const selectedId = ref<number | null>(null)

/** 空态出口：去研究工作台添加实体 */
function gotoResearch() {
  uiStore.setMainView('research')
}

/** MarketPanel 的轻提示原样上抛（App.vue 的 ToastHost 渲染） */
function onPanelToast(message: string) {
  toast.show(message)
}

onMounted(async () => {
  try {
    entities.value = await invoke<LinkedEntity[]>('market_list_linked_entities')
    // 默认选中第一个标的：左列点选是显式动作，默认值只服务"进来就想看"的用户
    if (entities.value.length > 0) selectedId.value = entities.value[0].entityId
  } catch (e) {
    console.error('加载已关联标的失败:', e)
    toast.show('加载已关联标的失败')
  } finally {
    loading.value = false
  }
})
</script>

<style scoped>
.market-view {
  flex: 1;
  min-width: 0;
  display: flex;
  background: var(--shell-bg);

  /* 排版尺度别名：与 BaseModal 同名定义一致——本视图不在弹窗里，
     那组变量拿不到，必须自带（与 ResearchWorkbench 同一处理） */
  --fs-modal-title: var(--fs-xl);
  --fs-modal-section: var(--fs-lg);
  --fs-modal-body: var(--fs-md);
  --fs-modal-label: var(--fs-sm);
  --fs-modal-meta: var(--fs-xs);
  --lh-modal-title: 1.35;
  --lh-modal-section: 1.5;
  --lh-modal-body: 1.65;
  --lh-modal-label: 1.4;
  --lh-modal-meta: 1.5;
}

/* 左列：与 ResearchWorkbench 的 side-nav 同构（用户在同一屏式样里切换时不需要重新学习） */
.mv-nav {
  width: 220px;
  flex-shrink: 0;
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
}
.mv-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-4);
}
.mv-head h3 {
  margin: 0;
  font-size: var(--fs-modal-title);
  font-weight: 600;
  color: var(--text-primary);
}
.mv-count {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

.mv-list {
  list-style: none;
  margin: 0;
  padding: 0 var(--sp-2) var(--sp-3);
  overflow-y: auto;
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-05);
}
.mv-item {
  width: 100%;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  border: none;
  background: none;
  padding: var(--sp-15) var(--sp-3);
  cursor: pointer;
  text-align: left;
  border-radius: var(--r-md);
  font-family: inherit;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.mv-item:hover { background: var(--fill); }
.mv-item.active { background: var(--primary-tint); }
.mv-item.active .mv-name { color: var(--primary-text); }
.mv-name {
  font-size: var(--fs-modal-body);
  font-weight: 500;
  color: var(--text-primary);
  line-height: var(--lh-modal-body);
}
.mv-symbol {
  font-size: var(--fs-modal-meta);
  /* 证券代码走等宽数字栈：代码是"数据"不是文案，与行情数字同一口径 */
  font-family: var(--font-num);
  color: var(--text-tertiary);
}

.mv-empty {
  padding: var(--sp-4);
  display: flex;
  flex-direction: column;
  gap: var(--sp-3);
}
.mv-empty p {
  margin: 0;
  font-size: var(--fs-modal-body);
  color: var(--text-secondary);
}

/* 右列：面板占满剩余宽度并自成滚动区 */
.mv-main {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  padding: var(--sp-5);
}
.mv-placeholder {
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
}
.mv-placeholder p {
  margin: 0;
  font-size: var(--fs-modal-body);
  color: var(--text-tertiary);
}
</style>
