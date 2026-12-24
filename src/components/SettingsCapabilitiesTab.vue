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
        <div v-if="mcpServers.length" class="cap-form cap-batch">
          <div class="cap-form-head">
            <div class="cap-form-title">分组共享密钥</div>
            <span class="cap-hint">每组保存一次，组内服务自动共用</span>
          </div>
          <div class="cap-batch-list">
            <div v-for="group in mcpGroups" :key="group.key" class="cap-batch-group">
              <div class="cap-batch-group-top">
                <strong>{{ group.label }}</strong>
                <span class="cap-tag">{{ group.servers.length }} 个</span>
                <span class="cap-tag" :class="{ 'is-on': configuredCredentialGroups.includes(group.key) }">
                  {{ configuredCredentialGroups.includes(group.key) ? '已配置密钥' : '未配置' }}
                </span>
                <button
                  class="btn btn-sm"
                  type="button"
                  :disabled="busy"
                  @click="toggleGroupExpand(group.key)"
                >
                  {{ expandedGroups.includes(group.key) ? '收起' : '查看服务' }}
                </button>
              </div>
              <div v-if="expandedGroups.includes(group.key)" class="cap-batch-members">
                <span v-for="s in group.servers" :key="s.id" class="cap-check">{{ s.id }}</span>
              </div>
              <div class="cap-form-row cap-group-key-row">
                <input
                  :value="credentialInputs[group.key] || ''"
                  type="password"
                  autocomplete="off"
                  class="s-input"
                  placeholder="粘贴该组 API Key（仅存 Windows 凭据管理器）"
                  :disabled="busy"
                  @input="credentialInputs[group.key] = ($event.target as HTMLInputElement).value"
                />
                <button
                  class="btn btn-sm btn-primary"
                  type="button"
                  :disabled="busy || !(credentialInputs[group.key] || '').trim()"
                  @click="saveCredential(group.key)"
                >保存密钥</button>
                <button
                  class="btn btn-sm btn-danger-text"
                  type="button"
                  :disabled="busy || !configuredCredentialGroups.includes(group.key)"
                  @click="removeCredential(group.key)"
                >清除</button>
              </div>
            </div>
          </div>
          <div class="cap-hint">密钥不写入应用数据库，也不回显；保存后组内服务需重新验证并启用。</div>
        </div>
        <div v-if="!mcpServers.length" class="cap-empty">尚未添加 MCP 服务。</div>
        <template v-for="group in mcpGroups" :key="group.key">
          <div class="cap-group-head">
            <strong>{{ group.label }}</strong>
            <span class="cap-tag">{{ group.servers.length }} 个</span>
            <span class="cap-tag" :class="{ 'is-on': group.enabledCount > 0 }">
              {{ group.enabledCount }} 个已启用
            </span>
            <button
              class="btn btn-sm cap-group-batch"
              type="button"
              :disabled="busy || !!batchBusyGroup || group.servers.every((s) => s.enabled)"
              @click="batchCheckGroup(group)"
            >
              {{ batchBusyGroup === group.key ? batchProgress : '批量验证并启用' }}
            </button>
          </div>
        <div v-for="s in group.servers" :key="s.id" class="cap-item">
          <div class="cap-item-top">
            <strong>{{ s.id }}</strong>
            <span class="cap-tag">{{ s.transport }}</span>
            <span class="cap-tag" :class="{ 'is-on': s.enabled }">
              {{ s.enabled ? '已启用' : s.contract_ok ? '已验证 · 未启用' : '未验证' }}
            </span>
            <span class="cap-item-actions">
              <button class="btn btn-sm" type="button" :disabled="busy || !!batchBusyGroup" @click="openEditMcp(s)">编辑</button>
              <button class="btn btn-sm" type="button" :disabled="busy || !!batchBusyGroup" @click="checkMcp(s.id, !s.enabled)">
                {{ s.enabled ? '停用' : '验证并启用' }}
              </button>
              <button class="btn btn-sm btn-danger-text" type="button" :disabled="busy || !!batchBusyGroup" @click="removeMcp(s.id)">
                移除
              </button>
            </span>
          </div>
          <div class="cap-item-desc">
            {{ s.transport === 'stdio' ? s.command : s.url }}
            <template v-if="s.tool_names.length"> · {{ s.tool_names.length }} 个只读工具</template>
          </div>
        </div>
        </template>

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

    <BaseModal :open="editOpen" title="编辑 MCP 服务" size="lg" @close="closeEditMcp">
      <div class="cap-modal-head">
        <div>
          <div class="cap-modal-title">编辑 MCP 服务</div>
          <div class="cap-hint">保存后服务将停用，需要重新验证并启用。</div>
        </div>
        <button class="btn btn-sm" type="button" :disabled="busy" @click="closeEditMcp">关闭</button>
      </div>
      <div class="cap-modal-body">
        <div class="cap-form-row">
          <input v-model="editForm.id" class="s-input" placeholder="服务 ID（不可修改）" disabled />
          <select v-model="editForm.transport" class="s-input" :disabled="busy">
            <option value="stdio">stdio 本地进程</option>
            <option value="loopback">loopback 127.0.0.1</option>
            <option value="remote">远程 HTTPS（需确认域名）</option>
          </select>
        </div>
        <template v-if="editForm.transport === 'stdio'">
          <div class="cap-form-row">
            <input v-model="editForm.command" class="s-input" placeholder="命令（如 npx）" :disabled="busy" />
            <input v-model="editForm.args" class="s-input" placeholder="参数，空格分隔" :disabled="busy" />
          </div>
        </template>
        <div v-else class="cap-form-row">
          <input
            v-model="editForm.url"
            class="s-input"
            :placeholder="editForm.transport === 'remote' ? 'https://mcp.example.com/mcp' : 'http://127.0.0.1:8080/mcp'"
            :disabled="busy"
          />
        </div>
        <div class="cap-form-row">
          <input
            v-model="editForm.envRefs"
            class="s-input"
            placeholder="环境变量名引用（KEY=VAR_NAME，多个用逗号分隔）"
            :disabled="busy"
          />
        </div>
      </div>
      <div class="cap-modal-foot">
        <button class="btn btn-form" type="button" :disabled="busy" @click="closeEditMcp">取消</button>
        <button class="btn btn-form btn-primary" type="button" :disabled="busy" @click="saveEditMcp">保存修改</button>
      </div>
    </BaseModal>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseModal from './BaseModal.vue'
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
const batchBusyGroup = ref('')
const batchProgress = ref('')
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
const mcpAddMode = ref('manual')
const mcpJsonText = ref('')
const mcpJsonFileName = ref('')
const skills = ref<SkillMeta[]>([])
const skillError = ref('')
const skillDir = ref('')

interface McpForm {
  id: string
  transport: string
  command: string
  args: string
  url: string
  envRefs: string
}

const mcpForm = reactive<McpForm>({
  id: '',
  transport: 'stdio',
  command: '',
  args: '',
  url: '',
  envRefs: ''
})
const editOpen = ref(false)
const editForm = reactive<McpForm>({
  id: '',
  transport: 'stdio',
  command: '',
  args: '',
  url: '',
  envRefs: ''
})
const configuredCredentialGroups = ref<string[]>([])
const credentialInputs = reactive<Record<string, string>>({})
const expandedGroups = ref<string[]>([])

interface McpGroup {
  key: string
  label: string
  servers: McpServer[]
  enabledCount: number
}

function mcpGroupOf(server: McpServer): { key: string; label: string } {
  if (server.transport === 'stdio') {
    const command = server.command.trim() || '未指定命令'
    return { key: `stdio:${command}`, label: `本地进程 · ${command}` }
  }
  try {
    const url = new URL(server.url)
    const host = url.host.toLowerCase()
    if (server.transport === 'loopback') {
      return { key: `loopback:${host}`, label: `本机服务 · ${host}` }
    }
    const label = host === 'mcp.windalice.com' ? 'Wind 金融数据 · mcp.windalice.com' : `远程服务 · ${host}`
    return { key: `remote:${host}`, label }
  } catch {
    return { key: `${server.transport}:invalid`, label: '地址待修正' }
  }
}

const mcpGroups = computed<McpGroup[]>(() => {
  const map = new Map<string, McpGroup>()
  for (const server of mcpServers.value) {
    const { key, label } = mcpGroupOf(server)
    const existing = map.get(key) || { key, label, servers: [], enabledCount: 0 }
    existing.servers.push(server)
    if (server.enabled) existing.enabledCount += 1
    map.set(key, existing)
  }
  return [...map.values()].sort((a, b) => a.label.localeCompare(b.label, 'zh-CN'))
})

function toggleGroupExpand(key: string): void {
  expandedGroups.value = expandedGroups.value.includes(key)
    ? expandedGroups.value.filter((item) => item !== key)
    : [...expandedGroups.value, key]
}

function resetMcpForm(form: McpForm): void {
  form.id = ''
  form.transport = 'stdio'
  form.command = ''
  form.args = ''
  form.url = ''
  form.envRefs = ''
}

function parseEnvRefs(text: string): [string, string][] {
  return text
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => {
      const parts = s.split('=')
      if (parts.length !== 2) throw new Error(`环境变量引用格式错误：${s}，应为 KEY=VAR_NAME`)
      const key = parts[0].trim()
      const value = parts[1].trim()
      if (!key || !value) throw new Error(`环境变量引用格式错误：${s}，应为 KEY=VAR_NAME`)
      return [key, value] as [string, string]
    })
}

function formConfig(form: McpForm): McpServer {
  return {
    id: form.id.trim(),
    transport: form.transport,
    command: form.transport === 'stdio' ? form.command.trim() : '',
    args: form.transport === 'stdio' && form.args.trim() ? form.args.trim().split(/\s+/) : [],
    env_refs: parseEnvRefs(form.envRefs),
    url: form.transport === 'stdio' ? '' : form.url.trim(),
    enabled: false,
    contract_ok: false,
    tool_names: []
  }
}

function showMcpError(error: unknown): void {
  toast.show(String(error), { duration: 6000 })
}

async function load(): Promise<void> {
  try {
    mcpServers.value = await invoke<McpServer[]>('agent_mcp_servers_list')
    configuredCredentialGroups.value = await invoke<string[]>('agent_mcp_credential_groups_list')
    approvedHosts.value = await invoke<ApprovedHost[]>('agent_mcp_hosts_list')
    skills.value = await invoke<SkillMeta[]>('agent_skills_list')
    localRoots.value = await invoke<string[]>('agent_local_roots_list')
    defaultRoot.value = localRoots.value[0] || ''
  } catch (e) {
    showMcpError(e)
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
  if (file.size > 256 * 1024) {
    showMcpError('JSON 文件超过 256 KB 上限')
    input.value = ''
    return
  }
  mcpJsonText.value = await file.text()
  mcpJsonFileName.value = file.name
  input.value = ''
}

async function addMcp(): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_server_save', { config: formConfig(mcpForm) })
    resetMcpForm(mcpForm)
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

function openEditMcp(server: McpServer): void {
  editForm.id = server.id
  editForm.transport = server.transport
  editForm.command = server.command
  editForm.args = server.args.join(' ')
  editForm.url = server.url
  editForm.envRefs = server.env_refs.map(([key, value]) => `${key}=${value}`).join(', ')
  editOpen.value = true
}

function closeEditMcp(): void {
  if (!busy.value) editOpen.value = false
}

async function saveEditMcp(): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_server_save', { config: formConfig(editForm) })
    editOpen.value = false
    toast.show('MCP 服务已保存，请重新验证并启用')
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function saveCredential(groupKey: string): Promise<void> {
  const apiKey = (credentialInputs[groupKey] || '').trim()
  if (!apiKey) return
  busy.value = true
  try {
    await invoke('agent_mcp_credential_save', { groupKey, apiKey })
    credentialInputs[groupKey] = ''
    toast.show('密钥已保存到 Windows 凭据管理器，请重新验证组内服务')
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function removeCredential(groupKey: string): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_credential_remove', { groupKey })
    credentialInputs[groupKey] = ''
    toast.show('已清除该分组密钥')
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function importMcpJson(): Promise<void> {
  busy.value = true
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
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function checkMcp(id: string, enable: boolean): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_server_check', { id, enable })
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function batchCheckGroup(group: McpGroup): Promise<void> {
  if (busy.value || batchBusyGroup.value) return
  const targets = group.servers.filter((s) => !s.enabled)
  if (!targets.length) return
  batchBusyGroup.value = group.key
  let ok = 0
  let failed = 0
  let firstError = ''
  try {
    for (let i = 0; i < targets.length; i += 1) {
      batchProgress.value = `验证中 ${i + 1}/${targets.length}`
      try {
        await invoke('agent_mcp_server_check', { id: targets[i].id, enable: true })
        ok += 1
      } catch (e) {
        failed += 1
        if (!firstError) firstError = String(e)
      }
      await load()
    }
    toast.show(
      `${group.label}：已启用 ${ok} 个${failed ? `，失败 ${failed} 个` : ''}`,
      { duration: 6000 }
    )
    if (firstError) showMcpError(firstError)
  } finally {
    batchBusyGroup.value = ''
    batchProgress.value = ''
  }
}

async function removeMcp(id: string): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_server_remove', { id })
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function approveHost(host: string): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_host_approve', { host })
    toast.show(`已确认远程域名 ${host}`)
    await load()
  } catch (e) {
    showMcpError(e)
  } finally {
    busy.value = false
  }
}

async function removeHost(host: string): Promise<void> {
  busy.value = true
  try {
    await invoke('agent_mcp_host_remove', { host })
    toast.show(`已移除远程域名 ${host}，对应服务已停用`)
    await load()
  } catch (e) {
    showMcpError(e)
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
.cap-batch-list {
  display: flex;
  flex-direction: column;
  gap: var(--sp-1);
  max-height: 216px;
  overflow-y: auto;
}
.cap-batch-group {
  padding: 6px 0;
  border-bottom: 1px solid var(--border);
}
.cap-batch-group:last-child {
  border-bottom: none;
}
.cap-batch-group-top {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
}
.cap-batch-group-top .cap-check {
  font-weight: 600;
  color: var(--text-primary);
}
.cap-batch-group-top .btn {
  margin-left: auto;
}
.cap-group-key-row {
  margin-top: 6px;
}
.cap-group-key-row .btn {
  flex-shrink: 0;
}
.cap-batch-members {
  display: flex;
  flex-wrap: wrap;
  gap: var(--sp-1) var(--sp-3);
  padding: var(--sp-1) 0 0 var(--sp-3);
}
.cap-group-head {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-35);
  background: var(--fill);
  font-size: var(--fs-xs);
  color: var(--text-secondary);
}
.cap-group-head strong {
  font-weight: 600;
}
.cap-group-batch {
  margin-left: auto;
  flex-shrink: 0;
}
.cap-check {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  cursor: pointer;
}
.cap-check input {
  accent-color: var(--primary, #3e8bff);
}
.cap-modal-head,
.cap-modal-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-3);
  padding: var(--sp-3) var(--sp-35);
}
.cap-modal-head {
  border-bottom: 1px solid var(--border);
}
.cap-modal-title {
  font-size: var(--fs-sm);
  font-weight: 600;
  color: var(--text-primary);
}
.cap-modal-body {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-3) var(--sp-35);
}
.cap-modal-foot {
  justify-content: flex-end;
  border-top: 1px solid var(--border);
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
