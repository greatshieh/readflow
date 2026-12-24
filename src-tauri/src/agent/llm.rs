//! Agent 循环用的单轮模型调用（非流式）
//!
//! # 为什么不复用 `ai::chat_with_messages`
//! 那个函数是为流式文本生成设计的：入参是扁平 `Message`，出参是拼接好的字符串，
//! 中间结构（`tool_calls`、`usage`）全被丢弃。Agent 循环恰恰要靠这两样东西做决策
//! （调哪个工具、还剩多少预算），因此必须拿到完整响应体。
//!
//! 但 HTTP 出口仍然只有一份：请求发给 [`crate::ai::post_chat_raw`]，超时、代理、
//! 状态码校验都在那里，本模块只负责构造请求体与解析响应。这样换服务商时
//! 不需要改两处凭据逻辑。
//!
//! # 为什么这一层不流式
//! 循环中间的模型回合是"决策"而不是"给人看的输出"，流式只会把 tool_calls 的拼接
//! 复杂度引进来。只有最终答案需要逐字呈现，那一步复用既有流式链路即可（Phase 3 接入）。

use serde_json::{json, Value};

use crate::ai::{self, AIProvider};

/// 模型单轮返回的 token 用量
#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    /// 输入 token
    pub prompt_tokens: u64,
    /// 输出 token
    pub completion_tokens: u64,
    /// 总 token（优先取服务端值，缺失时由前两项相加）
    pub total_tokens: u64,
}

impl Usage {
    /// 累加一轮用量
    pub fn add(&mut self, other: Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
    }
}

/// 模型请求调用的一次工具
#[derive(Debug, Clone)]
pub struct ToolCallReq {
    /// 调用 ID，回填 `tool` 消息时必须原样带回
    pub id: String,
    /// 工具名（可能是模型编造的）
    pub name: String,
    /// 参数的 JSON 文本（可能是非法 JSON）
    pub arguments: String,
}

/// 一轮模型返回
#[derive(Debug, Clone)]
pub struct Turn {
    /// 正文；纯工具调用回合通常为空
    pub content: Option<String>,
    /// 思考过程原文（部分服务商返回 `reasoning_content`）
    ///
    /// 带 `tools` 的思考请求在后续轮次必须完整回传上一轮的思考原文，
    /// 否则服务商会直接返回 400（DeepSeek 文档明确）。因此这里必须留住，
    /// 由 `runner::assistant_message` 原样回填，而不是当噪声丢掉。
    pub reasoning_content: Option<String>,
    /// 本回合请求的工具有序列表；空表示模型认为可以收尾
    pub calls: Vec<ToolCallReq>,
    /// 本回合用量
    pub usage: Usage,
}

pub async fn chat_turn(
    provider: &AIProvider,
    messages: &[Value],
    tools: &[Value],
    temperature: f32,
) -> Result<Turn, String> {
    let mut body = json!({
        "model": provider.model,
        "messages": messages,
        "temperature": temperature,
        // 非流式：循环中间回合要的是完整结构与 usage，不是逐字体验
        "stream": false,
    });
    // 与流式链路共用同一注入函数，避免两处协议漂移
    ai::reasoning::apply_reasoning(&mut body, &provider.reasoning);
    // 收敛回合不给工具：显式留空比省略更清楚，也让请求体在日志里可自解释
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        // auto 而不是 required：允许模型在证据足够时直接收尾，避免被逼着多调一次工具
        body["tool_choice"] = json!("auto");
    }

    let response = ai::post_chat_raw(provider, &body).await?;
    parse_turn(&response, messages, &body)
}

/// 把原始响应解析成 [`Turn`]
///
/// 单独抽成纯函数是为了能离线测试：协议细节（content 为 null、tool_calls 缺
/// arguments、usage 缺失）全部在这里兜住，不需要起网络。
fn parse_turn(response: &Value, messages: &[Value], body: &Value) -> Result<Turn, String> {
    let choice = response
        .get("choices")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| "响应缺少 choices 数组".to_string())?;
    let message = choice
        .get("message")
        .ok_or_else(|| "响应缺少 choices[0].message".to_string())?;

    // content 在纯工具调用回合里是 null 而不是缺省，两种都要当"没有正文"
    let content = message
        .get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty());

    // 思考原文：与 content 分开提取，非空才保留。
    // 不能把空串塞进回填消息——部分网关对空字符串与字段缺省的处理不同。
    let reasoning_content = message
        .get("reasoning_content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let mut calls = Vec::new();
    if let Some(arr) = message.get("tool_calls").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "tool_calls[] 缺少 id".to_string())?
                .to_string();
            let function = item
                .get("function")
                .ok_or_else(|| "tool_calls[] 缺少 function".to_string())?;
            let name = function
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "tool_calls[].function 缺少 name".to_string())?
                .to_string();
            // arguments 可能是空串（无参工具），缺失时按空对象处理，
            // 让下游统一走"解析 JSON"一条路径，不必到处判 Option
            let arguments = function
                .get("arguments")
                .and_then(|v| v.as_str())
                .unwrap_or("{}")
                .to_string();
            calls.push(ToolCallReq {
                id,
                name,
                arguments,
            });
        }
    }

    if content.is_none() && calls.is_empty() {
        return Err("模型返回了空回合（既无正文也无工具调用）".to_string());
    }

    Ok(Turn {
        content,
        reasoning_content,
        calls,
        usage: parse_usage(response, messages, body),
    })
}

/// 解析 usage，缺失时按字符数估算
///
/// # 为什么允许估算
/// 部分 OpenAI 兼容网关（尤其是本地推理服务）不返回 `usage`。此时若直接把预算
/// 记成 0，`max_total_tokens` 这道闸门就永远不触发——预算约束变成装饰。
/// 估算值只用于防爆，不用于计费报表，因此 `chars / 3` 的粗粒度足够：
/// 中英混排下每 token 大致落在 2–4 字符。
fn parse_usage(response: &Value, messages: &[Value], body: &Value) -> Usage {
    if let Some(u) = response.get("usage") {
        let prompt = u.get("prompt_tokens").and_then(|v| v.as_u64());
        let completion = u.get("completion_tokens").and_then(|v| v.as_u64());
        if prompt.is_some() || completion.is_some() {
            let prompt = prompt.unwrap_or(0);
            let completion = completion.unwrap_or(0);
            let total = u
                .get("total_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(prompt + completion);
            return Usage {
                prompt_tokens: prompt,
                completion_tokens: completion,
                total_tokens: total,
            };
        }
    }

    // 估算分支：输入按对话整体的字符数，输出按本轮响应体的字符数
    let input_chars = messages
        .iter()
        .map(|m| m.to_string().chars().count())
        .sum::<usize>()
        .max(body.to_string().chars().count() - messages.len());
    let output_chars = response.to_string().chars().count();
    let prompt = (input_chars / 3) as u64;
    let completion = (output_chars / 3) as u64;
    Usage {
        prompt_tokens: prompt,
        completion_tokens: completion,
        total_tokens: prompt + completion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_messages() -> Vec<Value> {
        vec![json!({"role": "user", "content": "测试"})]
    }

    #[test]
    fn parses_text_only_turn() {
        let response = json!({
            "choices": [{"message": {"role": "assistant", "content": "答案"}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
        });
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert_eq!(turn.content.as_deref(), Some("答案"));
        assert!(turn.calls.is_empty());
        assert_eq!(turn.usage.total_tokens, 15);
    }

    #[test]
    fn parses_tool_call_with_null_content() {
        let response = json!({
            "choices": [{"message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "list_events", "arguments": "{\"limit\":3}"}
                }]
            }}]
        });
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert!(turn.content.is_none());
        assert_eq!(turn.calls.len(), 1);
        assert_eq!(turn.calls[0].name, "list_events");
        assert_eq!(turn.calls[0].arguments, "{\"limit\":3}");
    }

    #[test]
    fn missing_arguments_becomes_empty_object() {
        let response = json!({
            "choices": [{"message": {
                "content": null,
                "tool_calls": [{"id": "c", "function": {"name": "no_args_tool"}}]
            }}]
        });
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert_eq!(turn.calls[0].arguments, "{}");
    }

    #[test]
    fn empty_turn_is_error() {
        let response = json!({"choices": [{"message": {"role": "assistant", "content": ""}}]});
        assert!(parse_turn(&response, &empty_messages(), &json!({})).is_err());
    }

    #[test]
    fn estimates_usage_when_absent() {
        let response = json!({"choices": [{"message": {"content": "一段比较长的回答内容"}}]});
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert!(turn.usage.total_tokens > 0, "缺失 usage 时必须估算出非零值");
    }

    #[test]
    fn extracts_reasoning_content_for_tool_turn() {
        let response = json!({
            "choices": [{"message": {
                "role": "assistant",
                "content": null,
                "reasoning_content": "先查事件再核对数字",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "list_events", "arguments": "{}"}
                }]
            }}]
        });
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert_eq!(turn.reasoning_content.as_deref(), Some("先查事件再核对数字"));
        assert_eq!(turn.calls.len(), 1);
    }

    #[test]
    fn empty_reasoning_content_becomes_none() {
        let response = json!({
            "choices": [{"message": {"content": "答案", "reasoning_content": ""}}]
        });
        let turn = parse_turn(&response, &empty_messages(), &json!({})).expect("应解析成功");
        assert!(turn.reasoning_content.is_none(), "空串不应进入回填消息");
    }
}
