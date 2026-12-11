<template>
  <div class="s-pane">
    <!-- ── 保存位置 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">保存位置</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">笔记目录</div>
            <div class="srow-desc">
              笔记存成普通的 .md 文件放在这里，可以用 Obsidian、Typora 打开，也能被 Git 管理
            </div>
          </div>
          <div class="srow-ctl srow-ctl--wide">
            <div class="notes-path">
              <input
                v-model="pathInput"
                class="s-input"
                placeholder="/Users/you/Documents/Notes"
                @blur="commit"
                @keydown.enter.prevent="commit"
              />
              <button class="btn btn-default" type="button" @click="pick">选择…</button>
            </div>
          </div>
        </div>

        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">当前状态</div>
            <div class="srow-desc">{{ stateText }}</div>
          </div>
          <div class="srow-ctl">
            <button
              class="btn btn-default btn-sm"
              type="button"
              :disabled="!notesStore.root || notesStore.scanning"
              @click="rescan"
            >
              {{ notesStore.scanning ? '扫描中…' : '重新扫描' }}
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- ── 说明 ─────────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">说明</div>
      <div class="s-card">
        <div class="srow srow--block">
          <ul class="notes-tips">
            <li>
              应用只保存一份索引（标题、字数、引用关系），<strong>正文永远以磁盘上的文件为准</strong>。
              改了根目录就重新扫一遍，内容一个字节都不会动。
            </li>
            <li>
              文章导出件（Obsidian 导出产生的 .md）也会出现在笔记列表里，标为只读——
              它们的正文由导出流程维护，在应用里改会被下次导出覆盖。
            </li>
            <li>
              删除笔记会移到目录下的 <code>.readflow-trash</code>，不会直接删除。
            </li>
            <li>
              与 Obsidian 的配合：把笔记目录指到 Vault 根即可共用一套文件；
              不想让导出件混进来，就把笔记目录指到 Vault 下的另一个子文件夹。
            </li>
          </ul>
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 设置 · 笔记 tab
 *
 * # 为什么路径不走 `useSettingText`
 * 那个 composable 直接写 settings 表。改变笔记根目录还必须**重扫索引**，否则列表
 * 里留着旧目录下的条目（相对路径在新根下指向别的东西）。这里统一走 `notes_save_root`
 * 命令，写配置与重建索引是一件事。
 *
 * # 为什么提交在失焦/回车，而不是每次输入
 * 路径是逐字输入的，中间态（`/home/u/Doc`）永远是坏路径。逐字校验只会不断弹错。
 */
import { computed, ref, watch } from 'vue'
import { useNotesStore } from '@/stores/notes'

const notesStore = useNotesStore()

const pathInput = ref(notesStore.root ?? '')
/** 上一次提交的值：失焦时若没变，不重复触发扫描 */
let committed = pathInput.value

// 在别处（如列表栏的"选择文件夹"）改了根目录，输入框要跟上
watch(
  () => notesStore.root,
  (v) => {
    if ((v ?? '') !== pathInput.value) {
      pathInput.value = v ?? ''
      committed = pathInput.value
    }
  }
)

const stateText = computed(() => {
  if (!notesStore.root) return '还没有指定目录，笔记功能暂不可用'
  if (notesStore.scanning) return '正在扫描…'
  const total = notesStore.notes.length
  const mine = notesStore.myNotes.length
  return `已连接，索引 ${total} 篇（自己写的 ${mine} 篇，文章导出件 ${total - mine} 篇）`
})

async function commit(): Promise<void> {
  const next = pathInput.value.trim()
  if (next === committed) return
  const ok = await notesStore.saveRoot(next)
  if (ok) committed = next
  else pathInput.value = committed
}

async function pick(): Promise<void> {
  const ok = await notesStore.pickRoot()
  if (ok) {
    pathInput.value = notesStore.root ?? ''
    committed = pathInput.value
  }
}

async function rescan(): Promise<void> {
  await notesStore.refresh(true)
  await notesStore.loadList()
}
</script>

<style scoped>
.notes-path {
  display: flex;
  gap: var(--sp-2);
  width: 100%;
}

.notes-path .s-input {
  flex: 1;
  min-width: 0;
}

.srow--block {
  display: block;
}

.notes-tips {
  margin: 0;
  padding-left: 18px;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  font-size: var(--fs-modal-label);
  line-height: 1.7;
  color: var(--text-secondary);
}

.notes-tips strong {
  font-weight: 500;
  color: var(--text-primary);
}

.notes-tips code {
  padding: 1px 4px;
  border-radius: 3px;
  background: var(--surface-muted);
  font-family: var(--font-num);
}
</style>
