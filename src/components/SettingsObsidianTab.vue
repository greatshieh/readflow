<template>
  <div class="s-pane">
    <!-- ── 导出位置 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">导出位置</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">Vault 路径</div>
            <div class="srow-desc">Obsidian 仓库根目录的绝对路径；文章写入其下的导出目录</div>
          </div>
          <div class="srow-ctl srow-ctl--wide">
            <div class="vault-path">
              <input
                class="s-input"
                v-model="vaultPath.value"
                placeholder="/Users/you/Documents/MyVault"
                @blur="vaultPath.flush()"
              />
              <button class="btn btn-default" type="button" @click="pick">选择…</button>
            </div>
          </div>
        </div>
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">导出目录</div>
            <div class="srow-desc">Vault 内的子文件夹名，留空使用 ReadFlow</div>
          </div>
          <div class="srow-ctl srow-ctl--w">
            <input
              class="s-input"
              v-model="exportFolder.value"
              placeholder="ReadFlow"
              @blur="exportFolder.flush()"
            />
          </div>
        </div>
      </div>
    </section>

    <!-- ── 内容 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">内容</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">同时导出译文</div>
            <div class="srow-desc">
              原文始终导出；开启且已有 AI 译文时，在同一篇笔记中追加「译文」节
            </div>
          </div>
          <div class="srow-ctl">
            <AppSwitch v-model="useTranslation" label="同时导出译文" />
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 设置 · Obsidian tab
 *
 * # 职责
 * 把文章导出为 Markdown 写入用户配置的 Vault：Vault 路径 / 导出目录 / 译文开关。
 *
 * # 保存模型
 * 三个字段即改即存。导出目录留空时写入默认值 ReadFlow——归一化规则收在字段定义里，
 * 后端不必再判断"空目录该用哪个名字"。
 *
 * Vault 路径允许为空：导出命令在用户实际导出时才校验并提示来这里填，
 * 不该因为"还没填路径"就拦住用户关掉设置面板。
 */
import { invoke } from '@tauri-apps/api/core'
import { useSettingFlag, useSettingText } from '@/composables/useSettingField'
import AppSwitch from './AppSwitch.vue'
import { useToastStore } from '@/stores/toast'

/** Vault 根目录与导出子目录（防抖 500ms 落库，失焦立即提交） */
const vaultPath = useSettingText('obsidian_vault_path', '')
const exportFolder = useSettingText('obsidian_export_folder', '', {
  normalize: (v) => v.trim() || 'ReadFlow',
})
/** 是否同时导出译文：缺省关闭（只导原文） */
const useTranslation = useSettingFlag('obsidian_use_translation', false)

const toast = useToastStore()

/**
 * 弹系统目录框选 Vault。取消返回 null，输入框保持原样。
 * 选中后写回字段并立即 flush——走 `useSettingText` 原有链路，底栏同步显示保存状态。
 */
async function pick(): Promise<void> {
  try {
    const path = await invoke<string | null>('pick_folder')
    if (!path) return
    vaultPath.value = path
    vaultPath.flush()
  } catch (e) {
    toast.show(String(e))
  }
}
</script>

<style scoped>
.vault-path {
  display: flex;
  gap: var(--sp-2);
  width: 100%;
}

.vault-path .s-input {
  flex: 1;
  min-width: 0;
}
</style>
