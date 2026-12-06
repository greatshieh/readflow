<template>
  <div class="s-pane">
    <!-- ── 当前数据量 ───────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">当前数据量</div>
      <div class="s-card">
        <div class="stats-grid" v-if="stats">
          <div class="stat-cell" v-for="cell in statCells" :key="cell.label">
            <div class="stat-num">{{ cell.value }}</div>
            <div class="stat-label">{{ cell.label }}</div>
          </div>
        </div>
        <div class="stats-loading" v-else>正在统计…</div>
      </div>
    </section>

    <!-- ── 备份与恢复 ───────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">备份与恢复</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">数据库备份</div>
            <div class="srow-desc">导出完整的 readflow.db（订阅源、文章与设置），用于迁移或防丢</div>
          </div>
          <div class="srow-ctl">
            <button class="btn btn-default" @click="handleBackup">备份</button>
            <button class="btn btn-default" @click="handleRestore">恢复</button>
          </div>
        </div>
        <div class="s-actions" v-if="backupMsg">
          <span class="action-hint">{{ backupMsg }}</span>
        </div>
      </div>
    </section>

    <!-- ── 磁盘占用 ─────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">磁盘占用</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">数据库文件</div>
            <div class="srow-desc" v-if="disk">
              {{ formatBytes(disk.total_bytes) }}，其中 {{ formatBytes(disk.free_bytes) }} 是删除后未回收的空闲页
            </div>
            <div class="srow-desc" v-else>正在读取…</div>
          </div>
          <div class="srow-ctl">
            <button class="btn btn-default" :disabled="vacuuming" @click="handleVacuum">
              {{ vacuuming ? '压缩中…' : '压缩数据库' }}
            </button>
          </div>
        </div>
        <div class="s-actions">
          <span class="action-hint">
            压缩会先备份、再检查完整性，期间界面会短暂无响应；不会删除任何数据
          </span>
        </div>
        <div class="s-actions" v-if="vacuumMsg">
          <span class="action-hint">{{ vacuumMsg }}</span>
        </div>
      </div>
    </section>

    <!-- ── 台账登记簿 ───────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">台账登记簿</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">完整性核对</div>
            <div class="srow-desc">
              论点变更、证据增删、报告生成都会记进一条哈希链。核对能发现绕开软件的改动，
              但不能阻止改动——它证明"没被无声改过"，不证明"内容正确"
            </div>
          </div>
          <div class="srow-ctl">
            <button class="btn btn-default" :disabled="verifying" @click="handleAuditVerify">
              {{ verifying ? '核对中…' : '核对' }}
            </button>
            <button class="btn btn-default" @click="handleExportHead">另存链头</button>
          </div>
        </div>
        <div class="s-actions" v-if="auditMsg">
          <span class="action-hint" :class="{ 'hint-bad': auditBroken }">{{ auditMsg }}</span>
        </div>
      </div>
    </section>

    <!-- ── 订阅源 ───────────────────────────────────────────────────────── -->
    <section class="s-section">
      <div class="s-section-head">订阅源</div>
      <div class="s-card">
        <div class="srow">
          <div class="srow-info">
            <div class="srow-title">OPML 导入导出</div>
            <div class="srow-desc">从 OPML 文件批量导入订阅源，或导出当前全部订阅源</div>
          </div>
          <div class="srow-ctl">
            <button class="btn btn-default" @click="handleImportOpml">导入</button>
            <button class="btn btn-default" @click="handleExportOpml">导出</button>
          </div>
        </div>
        <div class="s-actions" v-if="opmlMsg">
          <span class="action-hint">{{ opmlMsg }}</span>
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
/**
 * 设置 · 数据 tab
 *
 * # 职责
 * 只读的数据统计 + 数据库备份/恢复 + 订阅源 OPML 导入导出。
 *
 * # 与外部的边界
 * 本 tab 没有任何设置字段，所有操作都是即点即执行的命令，结果以行内提示反馈
 * （底栏的写入状态只反映 settings 表的写入，与这里无关）。
 * 挂载时自行拉取一次统计。
 */
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useFeedsStore } from '@/stores/feeds'
import { useModalStore } from '@/stores/modal'

/** 订阅源 store 实例：OPML 导入 / 导出走其后端 command */
const feedsStore = useFeedsStore()
/** 全局弹窗 store 实例 */
const modalStore = useModalStore()

/** 数据统计快照 */
interface Stats {
  feeds: number
  articles: number
  read: number
  unread: number
  bookmarks: number
}
/** 统计数据（进入本标签页时拉取一次） */
const stats = ref<Stats | null>(null)
/** 数据库磁盘占用快照（总大小 + 可回收空闲页） */
const disk = ref<DiskUsage | null>(null)
/** 压缩操作的反馈信息 */
const vacuumMsg = ref('')
/** 压缩进行中：按钮置灰，避免重复触发（VACUUM 会独占数据库） */
const vacuuming = ref(false)
/** 登记簿核对进行中 */
const verifying = ref(false)
/** 登记簿操作反馈 */
const auditMsg = ref('')
/** 核对结果是否发现断点（决定提示颜色） */
const auditBroken = ref(false)
/** 备份/恢复操作的反馈信息 */
const backupMsg = ref('')
/** OPML 操作的反馈信息（导入成功数 / 失败原因） */
const opmlMsg = ref('')

/** 磁盘占用（字段与后端 `db::DiskUsage` 一一对应） */
interface DiskUsage {
  total_bytes: number
  free_bytes: number
  page_size: number
  page_count: number
  freelist_count: number
}

/**
 * 把字节数格式化成可读大小
 *
 * 只保留一位小数，超过 1 GB 用 GB，否则用 MB——数据管理页不需要精确到 KB，
 * 精确值反而让人去算差值。
 *
 * @param bytes - 字节数
 * @returns 形如 `530.2 MB` 的字符串
 */
function formatBytes(bytes: number): string {
  const mb = bytes / 1048576
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb.toFixed(1)} MB`
}

/** 五格统计的展示顺序与文案（与后端字段一一对应） */
const statCells = computed(() => {
  const s = stats.value
  if (!s) return []
  return [
    { label: '订阅源', value: s.feeds },
    { label: '文章总数', value: s.articles },
    { label: '已读', value: s.read },
    { label: '未读', value: s.unread },
    { label: '收藏', value: s.bookmarks },
  ]
})

/**
 * 拉取全库数据统计
 *
 * 调用后端 `db_stats` 一次性汇总订阅源数、文章/已读/未读/收藏分布。
 *
 * @returns 无返回值；失败仅打印日志（统计非关键功能，不应打断设置）
 */
async function loadStats() {
  try {
    stats.value = await invoke<Stats>('db_stats')
  } catch (e) {
    console.error('加载统计失败:', e)
  }
}

// 挂载即拉取一次统计（本组件只在切到「数据」tab 时挂载）
onMounted(() => {
  void loadStats()
  void loadDiskUsage()
})

/**
 * 读取数据库磁盘占用
 *
 * 与统计分开取：统计查的是行数，占用读的是文件元数据与 PRAGMA，
 * 任一失败不该让另一块空白。
 *
 * @returns 无返回值；失败仅打印日志
 */
async function loadDiskUsage() {
  try {
    disk.value = await invoke<DiskUsage>('db_disk_usage')
  } catch (e) {
    console.error('读取磁盘占用失败:', e)
  }
}

/**
 * 压缩数据库（VACUUM）
 *
 * 后端会先备份、跑 integrity_check、合并 FTS 索引段，再执行 VACUUM。
 * 期间数据库被独占，其他读写会阻塞，所以按钮要置灰并提示。
 *
 * @returns 无返回值；结果通过 vacuumMsg 反馈
 */
async function handleVacuum() {
  const ok = await modalStore.showConfirm({
    title: '压缩数据库',
    message:
      '压缩会先备份当前数据库，再重建文件以回收已删除数据占用的空间。' +
      '期间界面会短暂无响应，需要约 2 倍库大小的临时磁盘空间。',
  })
  if (!ok) return

  vacuuming.value = true
  vacuumMsg.value = ''
  try {
    const r = await invoke<{
      before_bytes: number
      after_bytes: number
      freed_bytes: number
      backup_path: string
      fts_optimized: number
      fts_optimize_error: string | null
    }>('db_vacuum')
    const freed = formatBytes(r.freed_bytes)
    vacuumMsg.value =
      r.freed_bytes > 0
        ? `已从 ${formatBytes(r.before_bytes)} 压缩到 ${formatBytes(r.after_bytes)}，释放 ${freed}`
        : `已是紧凑状态（${formatBytes(r.after_bytes)}），本次未释放空间`
    // FTS 合并失败不阻断压缩，但必须如实告知，否则用户会以为索引也优化过了
    if (r.fts_optimize_error) {
      vacuumMsg.value += `；全文索引合并失败：${r.fts_optimize_error}`
    }
    await Promise.all([loadStats(), loadDiskUsage()])
  } catch (err) {
    vacuumMsg.value = '压缩失败：' + (err instanceof Error ? err.message : String(err))
  } finally {
    vacuuming.value = false
  }
}

/**
 * 核对台账登记簿
 *
 * 逐条重算哈希、检查序号与前后衔接。结果分三种说法：完整、有断点（给出第几条
 * 与原因）、空链。文案刻意不写"已保护"——它只能发现改动，不能阻止改动。
 *
 * @returns 无返回值；结果通过 auditMsg 反馈
 */
async function handleAuditVerify() {
  verifying.value = true
  auditMsg.value = ''
  auditBroken.value = false
  try {
    const r = await invoke<{
      entries: number
      head: string
      ok: boolean
      brokenAt: number
      reason: string
      path: string
    }>('audit_verify')
    if (r.entries === 0) {
      auditMsg.value = '登记簿还是空的：改一次论点或生成一份报告后就会有记录'
      return
    }
    if (r.ok) {
      auditMsg.value = `${r.entries} 条记录完整，链头 ${r.head.slice(0, 12)}…`
      return
    }
    auditBroken.value = true
    auditMsg.value = `第 ${r.brokenAt} 条起对不上：${r.reason}（文件：${r.path}）`
  } catch (err) {
    auditBroken.value = true
    auditMsg.value = '核对失败：' + (err instanceof Error ? err.message : String(err))
  } finally {
    verifying.value = false
  }
}

/**
 * 把当前链头另存成一份小文件
 *
 * 用途：抄到别处之后，即使整份登记簿被重写，也能靠这份记录发现"链头不对"。
 *
 * @returns 无返回值；结果通过 auditMsg 反馈
 */
async function handleExportHead() {
  try {
    const path = await invoke<string>('audit_export_head')
    auditBroken.value = false
    auditMsg.value = `链头已保存到 ${path}`
  } catch (err) {
    auditBroken.value = true
    auditMsg.value = '另存失败：' + (err instanceof Error ? err.message : String(err))
  }
}

/**
 * 数据库备份（导出 SQLite 文件）
 *
 * 保存路径由后端弹出系统「另存为」对话框，选好后由 Rust 直接复制文件
 * （不经 IPC 传 Base64——库可能有数百 MB）。返回 `null` 表示用户取消。
 *
 * @returns 无返回值
 */
async function handleBackup() {
  try {
    const dest = await invoke<string | null>('db_backup')
    backupMsg.value = dest ? `已导出到 ${dest}` : '已取消备份'
  } catch (err) {
    backupMsg.value = '备份失败：' + (err instanceof Error ? err.message : String(err))
  }
}

/**
 * 恢复数据库备份（选文件、校验、覆盖全在后端）
 *
 * 覆盖整个数据库属破坏性操作，先弹确认。后端在覆盖前会校验所选文件是否为 SQLite 库、
 * 拒绝"选中的就是当前库"，并把现有库留底为 `.before-restore`。
 *
 * 恢复成功后应用**必须重启**：连接池与后台调度器仍持有指向旧库的连接，
 * 不重启可能把旧页缓存写回新文件。故先展示提示、稍候再触发重启。
 *
 * @returns 无返回值；结果通过 backupMsg 反馈
 */
async function handleRestore() {
  const ok = await modalStore.showConfirm({
    title: '恢复数据库',
    message:
      '将用所选备份文件覆盖当前数据库，订阅源、文章与设置都会被替换。' +
      '当前数据库会先留底为 readflow.db.before-restore，恢复完成后应用将自动重启。',
  })
  if (!ok) return

  try {
    const src = await invoke<string | null>('db_restore')
    if (!src) {
      backupMsg.value = '已取消恢复'
      return
    }
    backupMsg.value = `已从 ${src} 恢复，正在重启…`
    // 刻意用裸 setTimeout 而非组件级定时器：该回调只触发重启、不写任何组件状态，
    // 且必须保证执行——若随组件卸载被清空，用户在这 1.2 秒内关掉设置面板，
    // 应用就不会重启，新库也就不会生效。
    setTimeout(() => {
      invoke('app_restart').catch((e) => console.error('重启应用失败:', e))
    }, 1200)
  } catch (err) {
    backupMsg.value = '恢复失败：' + (err instanceof Error ? err.message : String(err))
  }
}

/**
 * 导入 OPML 订阅源（选文件、读文件、解析入库全在后端）
 *
 * @returns 无返回值；取消返回 null，不算失败
 */
async function handleImportOpml() {
  try {
    const ids = await feedsStore.importOpml()
    opmlMsg.value = ids === null ? '已取消导入' : `成功导入 ${ids.length} 个订阅源`
  } catch (err) {
    opmlMsg.value = '导入失败：' + (err instanceof Error ? err.message : String(err))
  }
}

/**
 * 导出全部订阅源为 OPML 文件
 *
 * @returns 无返回值；取消返回 null，不算失败
 */
async function handleExportOpml() {
  try {
    const dest = await feedsStore.exportOpml()
    opmlMsg.value = dest ? `已导出到 ${dest}` : '已取消导出'
  } catch (err) {
    opmlMsg.value = '导出失败：' + (err instanceof Error ? err.message : String(err))
  }
}
</script>

<style scoped>
/* 行式布局原语在 styles.css；这里只保留统计网格与动作提示。 */

/* 统计网格：五格等分，格间用 1px 竖线分隔（不用 gap——gap 会让这张卡
   看起来像五个独立小卡，而它们表达的是同一组数据） */
.stats-grid {
  display: grid;
  grid-template-columns: repeat(5, 1fr);
}
.stat-cell {
  padding: var(--sp-3) var(--sp-2);
  text-align: center;
  border-left: 1px solid var(--border);
}
.stat-cell:first-child { border-left: none; }
/* 统计大数走 num 档（22）。五等分后每格内宽约 100px，6 位数（约 78px）仍不溢出；
   tabular-nums 让位数不同的数字右对齐 */
.stat-num {
  font-size: var(--fs-modal-num);
  font-weight: 500;
  line-height: var(--lh-modal-num);
  font-variant-numeric: tabular-nums;
  color: var(--text-primary);
}
.stat-label {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  margin-top: var(--sp-025);
}
.stats-loading {
  padding: var(--sp-4);
  text-align: center;
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
}

/* 断点提示用 danger 文字色：这不是"操作失败"，是"历史被改过"，严重程度不同 */
.hint-bad {
  color: var(--danger-text);
}

/* 动作结果提示：长路径允许任意位置折行，否则会把卡片撑出横向滚动条 */
.action-hint {
  font-size: var(--fs-modal-meta);
  color: var(--text-tertiary);
  min-width: 0;
  overflow-wrap: anywhere;
}
</style>
