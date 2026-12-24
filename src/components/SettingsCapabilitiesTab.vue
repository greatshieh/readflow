<template>
  <div class="s-pane cap-root">
    <section class="s-section">
      <div class="s-section-head">边界说明</div>
      <div class="s-card">
        <p class="cap-note">
          外部能力默认全部禁用，且只能只读。MCP 只接本机 stdio 进程、127.0.0.1，或经你逐域名确认的 HTTPS 远程服务，支持从 mcp.json 导入；
          Skills 可从本地目录安装，或由研究助手读取公开代码仓库的 SKILL.md 后提交待确认建议。
          环境变量只填变量名（如 MY_API_KEY），不填密钥明文。任何业务表写入仍须经过待确认提案，外部返回一律按数据处理。
        </p>
      </div>
    </section>

    <!-- MCP 客户端 -->
    <section class="s-section">
      <div class="s-section-head">MCP 服务</div>
      <div class="s-card">
        <div v-if="mcpError" class="cap-err">{{ mcpError }}</div>
        <div v-if="!mcpServers.length" class="cap-empty">尚未添加 MCP 服务。</div>
        <div v-for="s in mcpServers" :key="s.id" class="cap-item">
          <div class="cap-item-top">
            <strong>{{ s.id }}</strong>
            <span class="cap-tag">{{ s.transport }}</span>
            <span class="cap-tag" :class="{ 'is-on': s.enabled }">
              {{ s.enabled ? '已启用' : s.contract_ok ? '已验证 · 未启用' : '未验证' }}
            </span>
            <span class="cap-item-actions">
              <button class="btn btn-sm" type="button" :disabled="busy" @click="checkMcp(s.id, !s.enabled)">
                {{ s.enabled ? '停用' : '验证并启用' }}
              </button>
              <button class="btn btn-sm btn-danger-text" type="button" :disabled="busy" @click="removeMcp(s.id)">
                移除
              </button>
            </span>
          </div>
          <div class="cap-item-desc">
            {{ s.transport === 'stdio' ? s.command : s.url }}
            <template v-if="s.tool_names.length"> · {{ s.tool_names.length }} 个只读工具</template>
          </div>
        </div>

        <div class="cap-form">
          <div class="cap-form-head">
            <div class="cap-form-title">添加 MCP 服务</div>
            <SegmentedControl
              v-model="mcpAddMode"
              :options="mcpModeOptions"
              label="添加 MCP 服务的方式"
            />
          </div>

          <template v-if="mcpAddMode === 'manual'">
            <div class="cap-form-row">
              <input v-model="mcpForm.id" class="s-input" placeholder="服务名（如 files）" />
              <select v-model="mcpForm.transport" class="s-input">
                <option value="stdio">stdio 本地进程</option>
                <option value="loopback">loopback 127.0.0.1</option>
                <option value="remote">远程 HTTPS（需确认域名）</option>
              </select>
            </div>
            <div v-if="mcpForm.transport === 'stdio'" class="cap-form-row">
              <input v-model="mcpForm.command" class="s-input" placeholder="命令（如 npx）" />
              <input v-model="mcpForm.args" class="s-input" placeholder="参数，空格分隔" />
            </div>
            <div v-else class="cap-form-row">
              <input
                v-model="mcpForm.url"
                class="s-input"
                :placeholder="mcpForm.transport === 'remote' ? 'https://mcp.example.com/mcp' : 'http://127.0.0.1:8080/mcp'"
              />
            </div>
            <div class="cap-form-row">
              <input
                v-model="mcpForm.envRefs"
                class="s-input"
                placeholder="环境变量名引用（格式 KEY=VAR_NAME，多个用逗号分隔，禁填明文密钥）"
              />
              <button class="btn btn-form btn-primary" type="button" :disabled="busy" @click="addMcp">
                保存（默认禁用）
              </button>
            </div>
          </template>

          <template v-else>
            <div class="cap-form-row">
              <label class="cap-file">
                <input type="file" accept=".json,application/json" @change="onMcpJsonFile" />
                <span class="btn btn-form">{{ mcpJsonFileName || '选择 mcp.json 文件' }}</span>
              </label>
            </div>
            <textarea
              v-model="mcpJsonText"
              class="s-input cap-json"
              rows="5"
              spellcheck="false"
              placeholder='粘贴 mcp.json 内容，例如 {"mcpServers":{"files":{"command":"npx","args":["-y","@modelcontextprotocol/server-filesystem"]}}}'
            ></textarea>
            <div class="cap-form-row cap-form-foot">
              <span class="cap-hint">接受 stdio、127.0.0.1 与 HTTPS 公网域名；远程域名须逐个确认后才能启用；env 值必须是变量名引用。</span>
              <button class="btn btn-form btn-primary" type="button" :disabled="busy" @click="importMcpJson">
                解析并导入（默认禁用）
              </button>
            </div>
          </template>
        </div>
      </div>
    </section>

    <!-- 远程 MCP 域名白名单：逐域名确认后才允许契约测试与启用 -->
    <section class="s-section">
      <div class="s-section-head">远程 MCP 域名白名单</div>
      <div class="s-card">
        <p class="cap-note">
          远程 MCP 会把工具调用发往外部服务器。只有你在这里逐域名确认的 HTTPS 域名（443 端口）才能验证并启用；
          移除域名会立即停用对应的远程服务。
        </p>
        <div v-if="pendingRemoteHosts.length" class="cap-form">
          <div class="cap-form-title">待确认域名</div>
          <div v-for="host in pendingRemoteHosts" :key="host" class="cap-item">
            <div class="cap-item-top">
              <strong>{{ host }}</strong>
              <span class="cap-item-actions">
                <button class="btn btn-sm btn-primary" type="button" :disabled="busy" @click="approveHost(host)">
                  确认域名
                </button>
              </span>
            </div>
            <div class="cap-item-desc">确认后仍需在「MCP 服务」里逐个验证并启用。</div>
          </div>
        </div>
        <div v-if="approvedHosts.length" class="cap-form">
          <div class="cap-form-title">已确认域名</div>
          <div v-for="h in approvedHosts" :key="h.host" class="cap-item">
            <div class="cap-item-top">
              <strong>{{ h.host }}</strong>
              <span class="cap-item-actions">
                <button class="btn btn-sm btn-danger-text" type="button" :disabled="busy" @click="removeHost(h.host)">
                  移除
                </button>
              </span>
            </div>
          </div>
        </div>
        <div v-if="!pendingRemoteHosts.length && !approvedHosts.length" class="cap-empty">
          暂无远程 MCP 域名。
        </div>
      </div>
    </section>

    <!-- Skills 能力包 -->
    <section class="s-section">
      <div class="s-section-head">本地 Skills</div>
      <div class="s-card">
        <div v-if="skillError" class="cap-err">{{ skillError }}</div>
        <div v-if="!skills.length" class="cap-empty">尚未安装本地技能包。</div>
        <div v-for="sk in skills" :key="sk.name" class="cap-item">
          <div class="cap-item-top">
            <strong>{{ sk.name }}</strong>
            <span class="cap-tag">{{ sk.version || '1.0' }}</span>
            <span class="cap-tag" :class="{ 'is-on': sk.enabled }">
              {{ sk.enabled ? '已启用' : '未启用' }}
            </span>
            <span class="cap-item-actions">
              <button class="btn btn-sm" type="button" :disabled="busy" @click="toggleSkill(sk.name, !sk.enabled)">
                {{ sk.enabled ? '停用' : '启用' }}
              </button>
              <button class="btn btn-sm btn-danger-text" type="button" :disabled="busy" @click="uninstallSkill(sk.name)">
                卸载
              </button>
            </span>
          </div>
          <div class="cap-item-desc">{{ sk.description }}</div>
        </div>

        <div class="cap-form">
          <div class="cap-form-title">从本地目录安装</div>
          <div class="cap-form-row">
            <input
              v-model="skillDir"
              class="s-input"
              placeholder="包含 SKILL.md 的本地目录绝对路径"
            />
            <button class="btn btn-form btn-primary" type="button" :disabled="busy" @click="installSkill">
              安装（默认禁用）
            </button>
          </div>
          <div class="cap-hint">也可在研究助手里输入「请阅读 https://github.com/xxx/xxx，安装 xxx skill」，经你确认后才落盘。</div>
        </div>
      </div>
    </section>

    <!-- 通用本地 Agent 的授权目录 -->
    <section class="s-section">
      <div class="s-section-head">本地工作区授权</div>
      <div class="s-card">
        <p class="cap-note">
          研究助手可直接读写这些目录内的文件、生成报告并执行白名单命令。默认工作区为应用数据目录下的 workspace；
          所有写入都先备份并留痕，可在研究助手「待确认 → 本地操作」里一键撤销。禁止直接修改数据库文件。
        </p>
        <div v-for="r in localRoots" :key="r" class="cap-item">
          <div class="cap-item-top">
            <strong>{{ r }}</strong>
            <span class="cap-item-actions">
              <span v-if="r === defaultRoot" class="cap-hint">默认工作区</span>
              <button
                v-else
                class="btn btn-sm btn-danger-text"
                type="button"
                :disabled="busy"
                @click="removeRoot(r)"
              >移除</button>
            </span>
          </div>
        </div>
        <div class="cap-form">
          <div class="cap-form-title">添加授权目录</div>
          <div class="cap-form-row">
            <input
              v-model="newRoot"
              class="s-input"
              placeholder="目录绝对路径，例如 C:\Users\...\Documents\Project"
            />
            <button
              class="btn btn-form btn-primary"
              type="button"
              :disabled="busy || !newRoot.trim()"
              @click="addRoot"
            >添加</button>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import SegmentedControl from './SegmentedControl.vue'
import { useToastStore } from '@/stores/toast'

const toast = useToastStore()

interface McpServer {
  id: string
  transport: string
  command: string
  args: string[]
  env_refs: [string, string][]
  url: string
  enabled: boolean
  contract_ok: boolean
  tool_names: string[]
}

interface ApprovedHost {
  host: string
  approved_at: string
}

interface SkillMeta {
  name: string
  description: string
  version: string
  permissions: string
  enabled: boolean
  contractOk: boolean
  path: string
}

const mcpModeOptions = [
  { value: 'manual', label: '手动填写' },
  { value: 'json', label: '从 JSON 导入' }
]

const busy = ref(false)
const localRoots = ref<string[]>([])
const defaultRoot = ref('')
const newRoot = ref('')
const mcpServers = ref<McpServer[]>([])
const approvedHosts = ref<ApprovedHost[]>([])
const pendingRemoteHosts = computed(() => {
  const approved = new Set(approvedHosts.value.map((h) => h.host.toLowerCase()))
  const pending = new Set<string>()
  for (const server of mcpServers.value) {
    if (server.transport !== 'remote') continue
    try {
      const host = new URL(server.url).hostname.toLowerCase()
      if (host && !approved.has(host)) pending.add(host)
    } catch {
      // 非法 URL 由后端校验报错，这里不展示
    }
  }
  return [...pending].sort()
})
const mcpError = ref('')
const mcpAddMode = ref('manual')
const mcpJsonText = ref('')
const mcpJsonFileName = ref('')
const skills = ref<SkillMeta[]>([])
const skillError = ref('')
const skillDir = ref('')

const mcpForm = reactive({
  id: '',
  transport: 'stdio',
  command: '',
  args: '',
  url: '',
  envRefs: ''
})

async function load(): Promise<void> {
  try {
    mcpServers.value = await invoke<McpServer[]>('agent_mcp_servers_list')
    approvedHosts.value = await invoke<ApprovedHost[]>('agent_mcp_hosts_list')
    skills.value = await invoke<SkillMeta[]>('agent_skills_list')
    localRoots.value = await invoke<string[]>('agent_local_roots_list')
    defaultRoot.value = localRoots.value[0] || ''
  } catch (e) {
    mcpError.value = String(e)
  }
}

onMounted(load)

async function addRoot(): Promise<void> {
  const path = newRoot.value.trim()
  if (!path) return
  busy.value = true
  try {
    await invoke('agent_local_root_add', { path })
    newRoot.value = ''
    toast.show('已添加授权目录')
    await load()
  } catch (e) {
    toast.show(String(e))
  } finally {
    busy.value = false
  }
}

async function removeRoot(path: string): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_local_root_remove', { path })
    toast.show('已移除授权目录')
    await load()
  } catch (e) {
    toast.show(String(e))
  } finally {
    busy.value = false
  }
}

async function onMcpJsonFile(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  mcpError.value = ''
  if (file.size > 256 * 1024) {
    mcpError.value = 'JSON 文件超过 256 KB 上限'
    input.value = ''
    return
  }
  mcpJsonText.value = await file.text()
  mcpJsonFileName.value = file.name
  input.value = ''
}

async function addMcp(): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    const envRefs: [string, string][] = mcpForm.envRefs
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
      .map((s) => {
        const [k, v] = s.split('=').map((x) => x.trim())
        return [k || '', v || ''] as [string, string]
      })
    await invoke('agent_mcp_server_save', {
      config: {
        id: mcpForm.id.trim(),
        transport: mcpForm.transport,
        command: mcpForm.command.trim(),
        args: mcpForm.args.trim() ? mcpForm.args.trim().split(/\s+/) : [],
        env_refs: envRefs,
        url: mcpForm.url.trim(),
        enabled: false,
        contract_ok: false,
        tool_names: []
      }
    })
    mcpForm.id = ''
    mcpForm.command = ''
    mcpForm.args = ''
    mcpForm.url = ''
    mcpForm.envRefs = ''
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function importMcpJson(): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    const imported = await invoke<McpServer[]>('agent_mcp_import_json', {
      jsonText: mcpJsonText.value
    })
    mcpJsonText.value = ''
    mcpJsonFileName.value = ''
    const remoteCount = imported.filter((s) => s.transport === 'remote').length
    toast.show(
      remoteCount
        ? `已导入 ${imported.length} 个服务（含 ${remoteCount} 个远程服务，需先确认域名再验证启用）`
        : `已导入 ${imported.length} 个服务（默认禁用，需逐个验证并启用）`
    )
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function checkMcp(id: string, enable: boolean): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    await invoke('agent_mcp_server_check', { id, enable })
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function removeMcp(id: string): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    await invoke('agent_mcp_server_remove', { id })
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function approveHost(host: string): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    await invoke('agent_mcp_host_approve', { host })
    toast.show(`已确认远程域名 ${host}`)
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function removeHost(host: string): Promise<void> {
  busy.value = true
  mcpError.value = ''
  try {
    await invoke('agent_mcp_host_remove', { host })
    toast.show(`已移除远程域名 ${host}，对应服务已停用`)
    await load()
  } catch (e) {
    mcpError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function installSkill(): Promise<void> {
  busy.value = true
  skillError.value = ''
  try {
    await invoke('agent_skill_install', { sourceDir: skillDir.value.trim() })
    skillDir.value = ''
    await load()
  } catch (e) {
    skillError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function toggleSkill(name: string, enabled: boolean): Promise<void> {
  busy.value = true
  skillError.value = ''
  try {
    await invoke('agent_skill_set_enabled', { name, enabled })
    await load()
  } catch (e) {
    skillError.value = String(e)
  } finally {
    busy.value = false
  }
}

async function uninstallSkill(name: string): Promise<void> {
  busy.value = true
  skillError.value = ''
  try {
    await invoke('agent_skill_uninstall', { name })
    await load()
  } catch (e) {
    skillError.value = String(e)
  } finally {
    busy.value = false
  }
}
</script>

<style scoped>
.cap-note {
  margin: 0;
  padding: var(--sp-3) var(--sp-35);
  font-size: var(--fs-xs);
  line-height: 1.7;
  color: var(--text-secondary);
}
.cap-empty {
  padding: var(--sp-3) var(--sp-35);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.cap-err {
  margin: var(--sp-2) var(--sp-35) 0;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  background: var(--danger-tint, var(--fill));
  color: var(--danger-text, var(--text-primary));
  font-size: var(--fs-xs);
  line-height: 1.5;
}
.cap-item {
  padding: var(--sp-3) var(--sp-35);
}
.cap-item + .cap-item {
  border-top: 1px solid var(--border);
}
.cap-item-top {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  flex-wrap: wrap;
  font-size: var(--fs-sm);
  color: var(--text-primary);
}
.cap-tag {
  padding: 1px 6px;
  border-radius: var(--r-sm);
  background: var(--fill);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.cap-tag.is-on {
  background: var(--primary-tint);
  color: var(--primary-text);
}
.cap-item-desc {
  margin-top: 4px;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  word-break: break-all;
}
.cap-item-actions {
  margin-left: auto;
  display: flex;
  gap: var(--sp-1);
}
.cap-form {
  padding: var(--sp-3) var(--sp-35);
  border-top: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
}
.cap-form-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-3);
}
.cap-form-title {
  font-size: var(--fs-xs);
  font-weight: 600;
  color: var(--text-secondary);
}
.cap-form-row {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  flex-wrap: wrap;
}
.cap-form-row .s-input { flex: 1; min-width: 140px; }
.cap-form-foot { justify-content: space-between; }
.cap-form-foot .btn { flex-shrink: 0; }
.cap-hint {
  font-size: var(--fs-xs);
  line-height: 1.6;
  color: var(--text-tertiary);
}
.cap-file {
  display: inline-flex;
  align-items: center;
  cursor: pointer;
}
.cap-file input {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
}
.cap-json {
  width: 100%;
  height: auto;
  min-height: 120px;
  padding: var(--sp-2) var(--sp-15);
  resize: vertical;
  font-family: var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
  line-height: 1.6;
}
</style>
