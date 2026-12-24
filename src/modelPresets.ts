/**
 * 内置模型服务商与模型预设（静态常量，随应用打包，不联网拉取）
 *
 * # 为什么是静态表
 * 守住「无云端」约束：不引入版本接口、不远程拉取模型清单。
 * 清单中的 URL 与模型名于 2026-12-22 核实，模型名迭代快，输入框始终可手改，
 * 界面标注「以服务商控制台为准」，不把预设当锁死的下拉。
 *
 * # 思考判断依据
 * 依据「服务商 + 模型条目元数据」，不是拿模型名做字符串匹配——
 * 用户可手改模型名，同一模型名经不同网关转发时协议行为也可能不同。
 * 手填未知模型时-family 为 none，后端一律不注入思考参数。
 *
 * # 与后端的契约
 * 字段值直接对应 Rust 侧 `ai::reasoning::{ThinkingMode, ReasoningFamily}`：
 * - thinking: auto / on / off → ai_{id}_thinking
 * - family: none / thinking_type / enable_thinking / enable_thinking_wrapped / reasoning_effort
 *   → ai_{id}_thinking_family
 * - defaultEffort → ai_{id}_thinking_effort
 * - always_on → ai_{id}_thinking_always_on = "1"
 */

export type ThinkingCapability = 'supported' | 'always_on' | 'unsupported' | 'none'

export type ReasoningFamily =
  | 'none'
  | 'thinking_type'
  | 'enable_thinking'
  | 'enable_thinking_wrapped'
  | 'reasoning_effort'

export interface ModelPreset {
  /** 模型名（可直接手改） */
  name: string
  /** 思考能力：supported 可开关 / always_on 常开不可关 / unsupported 不注入 */
  thinking: ThinkingCapability
  /** 思考参数族，与后端 ReasoningFamily 枚举一致 */
  family: ReasoningFamily
  /** 默认思考档位 */
  defaultEffort?: string
  /** 可选档位（UI 下拉用） */
  efforts?: string[]
  /** 备注，如「旗舰，思考成本高」 */
  note?: string
}

export interface ProviderPreset {
  id: string
  label: string
  baseUrl: string
  defaultModel: string
  models: ModelPreset[]
  /** 该服务商的隐私提示 */
  privacy?: string
  note?: string
}

/** 常用思考档位（取值以服务商参数族为准） */
const EFFORTS = ['low', 'medium', 'high', 'max']

export const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    id: 'deepseek',
    label: 'DeepSeek',
    baseUrl: 'https://api.deepseek.com',
    defaultModel: 'deepseek-flash',
    privacy: '原文与上下文发往 DeepSeek',
    models: [
      { name: 'deepseek-flash', thinking: 'supported', family: 'thinking_type', defaultEffort: 'high', efforts: EFFORTS },
      { name: 'deepseek-v4-pro', thinking: 'supported', family: 'thinking_type', defaultEffort: 'max', efforts: EFFORTS, note: '旗舰，思考成本高' },
    ],
    note: '旧名 deepseek-chat / deepseek-reasoner 已弃用，不入预设',
  },
  {
    id: 'qwen',
    label: '通义千问',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    defaultModel: 'qwen3.8-flash',
    privacy: '原文与上下文发往阿里云',
    models: [
      { name: 'qwen3.8-flash', thinking: 'supported', family: 'enable_thinking', defaultEffort: 'medium', efforts: EFFORTS },
      { name: 'qwen4-max', thinking: 'supported', family: 'enable_thinking', defaultEffort: 'high', efforts: EFFORTS, note: '旗舰，思考成本高' },
    ],
  },
  {
    id: 'glm',
    label: '智谱 GLM',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    defaultModel: 'glm-5.3-flash',
    privacy: '原文与上下文发往智谱',
    models: [
      { name: 'glm-5.3-flash', thinking: 'always_on', family: 'reasoning_effort', defaultEffort: 'medium', efforts: EFFORTS, note: '5.3 起思考常开，无法关闭' },
      { name: 'glm-5.4', thinking: 'always_on', family: 'reasoning_effort', defaultEffort: 'high', efforts: EFFORTS, note: '旗舰，思考常开' },
    ],
  },
  {
    id: 'kimi',
    label: 'Kimi',
    baseUrl: 'https://api.moonshot.cn/v1',
    defaultModel: 'kimi-k3',
    privacy: '原文与上下文发往月之暗面',
    models: [
      { name: 'kimi-k3', thinking: 'always_on', family: 'reasoning_effort', defaultEffort: 'max', efforts: EFFORTS, note: 'K3 不支持关闭思考' },
    ],
    note: '海外域名可填 https://api.moonshot.ai/v1',
  },
  {
    id: 'doubao',
    label: '豆包 / 火山方舟',
    baseUrl: 'https://ark.cn-beijing.volces.com/api/v3',
    defaultModel: 'doubao-seed-evolving',
    privacy: '原文与上下文发往火山引擎',
    models: [
      { name: 'doubao-seed-evolving', thinking: 'supported', family: 'thinking_type', defaultEffort: 'medium', efforts: EFFORTS },
    ],
    note: '也可填控制台 ep- 接入点 ID；部分模型思考常开',
  },
  {
    id: 'minimax',
    label: 'MiniMax',
    baseUrl: 'https://api.minimax.cn/v1',
    defaultModel: 'MiniMax-M4',
    privacy: '原文与上下文发往 MiniMax',
    models: [
      { name: 'MiniMax-M4', thinking: 'supported', family: 'reasoning_effort', defaultEffort: 'medium', efforts: EFFORTS },
    ],
    note: '国际站可填 https://api.minimax.io/v1',
  },
  {
    id: 'siliconflow',
    label: '硅基流动',
    baseUrl: 'https://api.siliconflow.cn/v1',
    defaultModel: 'deepseek-ai/DeepSeek-V4.1-Flash',
    privacy: '原文与上下文发往硅基流动',
    models: [
      { name: 'deepseek-ai/DeepSeek-V4.1-Flash', thinking: 'none', family: 'none', note: '转发层行为不保证，不注入思考参数' },
    ],
    note: '模型名须带厂商前缀；一个 Key 覆盖多模型',
  },
  {
    id: 'openai',
    label: 'OpenAI',
    baseUrl: 'https://api.openai.com/v1',
    defaultModel: 'gpt-5.6-luna',
    privacy: '原文与上下文发往 OpenAI',
    models: [
      { name: 'gpt-5.6-luna', thinking: 'supported', family: 'reasoning_effort', defaultEffort: 'medium', efforts: EFFORTS },
      { name: 'gpt-5.6-sol', thinking: 'supported', family: 'reasoning_effort', defaultEffort: 'high', efforts: EFFORTS, note: '旗舰，思考成本高' },
    ],
    note: '拒收 thinking 字段，勿注入',
  },
  {
    id: 'gemini',
    label: 'Gemini',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    defaultModel: 'gemini-3.5-flash',
    privacy: '原文与上下文发往 Google',
    models: [
      { name: 'gemini-3.5-flash', thinking: 'supported', family: 'reasoning_effort', defaultEffort: 'medium', efforts: EFFORTS },
      { name: 'gemini-3.5-pro', thinking: 'always_on', family: 'reasoning_effort', defaultEffort: 'high', efforts: EFFORTS, note: 'Pro 档无法关闭思考' },
    ],
  },
  {
    id: 'ollama',
    label: 'Ollama（本机）',
    baseUrl: 'http://localhost:11434/v1',
    defaultModel: '',
    privacy: '数据不出机',
    models: [
      { name: '', thinking: 'unsupported', family: 'none', note: '填本机已拉取的 tag，如 qwen3:8b；仅适合摘要/翻译' },
    ],
    note: 'Key 填任意占位符（后端要求非空）；本地小模型不保证稳定工具调用',
  },
  {
    id: 'custom',
    label: '自定义',
    baseUrl: '',
    defaultModel: '',
    models: [{ name: '', thinking: 'none', family: 'none', note: '保留现有手填，不限制' }],
  },
]

/** 按当前模型名查找元数据；手改过的未知模型返回 null */
export function findModelMeta(providerId: string, modelName: string): ModelPreset | null {
  const provider = PROVIDER_PRESETS.find((p) => p.id === providerId)
  if (!provider) return null
  const trimmed = modelName.trim()
  if (!trimmed) return null
  return provider.models.find((m) => m.name === trimmed) ?? null
}

/** 由模型元数据得到需要落库的思考设置项（供 SettingsAiTab 统一写入） */
export function reasoningSettingsFor(
  providerId: string,
  modelName: string,
): { family: string; alwaysOn: string; effort: string } {
  const meta = findModelMeta(providerId, modelName)
  if (!meta) {
    return { family: 'none', alwaysOn: '0', effort: '' }
  }
  return {
    family: meta.family,
    alwaysOn: meta.thinking === 'always_on' ? '1' : '0',
    effort: meta.defaultEffort ?? '',
  }
}
