//! Agent 主循环：有界自主的核心
//!
//! # 四条出口，缺一条就是事故
//! 1. `max_steps` —— 模型可以无限次"再查一次"，不设上限就是账单事故；
//! 2. `max_total_tokens` —— 步数有限但单步上下文可能暴涨（工具返回大段正文）；
//! 3. `wall_clock` —— 用户等不了十分钟，超时必须有明确出口；
//! 4. `no_progress` —— 连续若干轮调用完全相同的工具+参数，说明模型卡住了，
//!    继续放行只会重复烧钱。
//!
//! 前三条在**每步开始前**检查；第四条在每步执行后判定。
//!
//! # 为什么限制触发不是 `Err`
//! 触发限制时手里通常已经有若干条查到的证据，直接报错等于把这些证据丢掉。
//! 所以这里走"强制收敛"：不给工具，再问一次"基于已有结果作答"，然后返回
//! 部分结果 + 明确的停止原因。前端据此提示"未完成"，用户知道该缩小问题。
//!
//! # 为什么重试只给模型调用、不给工具
//! 模型调用失败多来自网络抖动或网关 5xx，重试一次命中率高。工具失败多是参数错
//! 或本地库确实没有数据，原样重试必然得到同样结果，只会白烧一步。让模型看到
//! 错误分类并自行改参数，才是有效的恢复路径。

use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::ai::AIProvider;

use super::error::{AgentError, ToolError};
use super::llm::{self, ToolCallReq, Usage};
use super::tool::{ToolCtx, ToolOutput, ToolRegistry};
use super::trace;

/// 单次工具执行的墙钟上限
///
/// 8 秒的依据：本层工具全是本地 SQLite 查询，正常在毫秒级；给到 8 秒是为了覆盖
/// 冷启动与库锁等待，同时保证即使某个工具卡死，也不会让整轮停在那里——
/// 循环自身还有总墙钟兜底，但单工具卡住会让"总超时"变成唯一出口，体验很差。
const TOOL_TIMEOUT: Duration = Duration::from_secs(8);

/// 模型调用失败后的重试退避基数
const RETRY_BACKOFF: Duration = Duration::from_millis(500);

/// 自主循环的硬上限
#[derive(Debug, Clone)]
pub struct Limits {
    /// 最大步数（一次工具调用回合算一步）
    pub max_steps: u32,
    /// 累计 token 上限
    pub max_total_tokens: u64,
    /// 总墙钟上限
    pub wall_clock: Duration,
    /// 连续无进展多少轮即收敛
    pub no_progress_steps: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // 8 步覆盖"检索 → 看时间线 → 查论点 → 补一次 → 作答"的常见路径
            max_steps: 8,
            // 60k 大约是一次多步研究的量级；超过这个数说明问题该被拆小
            max_total_tokens: 60_000,
            wall_clock: Duration::from_secs(90),
            no_progress_steps: 2,
        }
    }
}

impl Limits {
    /// 把外部传入的值夹到安全区间
    ///
    /// 允许前端调参，但不允许把上限调到"等于没上限"：`max_steps = 0` 会让循环
    /// 一次都不跑，``max_steps = 100`` 则会变成事实上的无界循环。两个方向都要夹。
    pub fn sanitized(mut self) -> Self {
        self.max_steps = self.max_steps.clamp(1, 20);
        self.max_total_tokens = self.max_total_tokens.clamp(2_000, 200_000);
        self.no_progress_steps = self.no_progress_steps.clamp(1, 5);
        if self.wall_clock < Duration::from_secs(5) {
            self.wall_clock = Duration::from_secs(5);
        }
        if self.wall_clock > Duration::from_secs(300) {
            self.wall_clock = Duration::from_secs(300);
        }
        self
    }
}

/// 循环的停止原因
///
/// 用字符串常量而非 enum 序列化，是为了让前端与 trace 表共用同一套词表，
/// 加一种出口时不会出现"前端不认识的新枚举值"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// 模型自行收尾
    Answered,
    /// 步数用尽
    MaxSteps,
    /// token 预算用尽
    Budget,
    /// 墙钟超时
    WallClock,
    /// 连续无进展被强制收敛
    NoProgress,
}

impl StopReason {
    /// 稳定标识（同时用于 trace 与前端）
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::MaxSteps => "max_steps",
            Self::Budget => "budget",
            Self::WallClock => "wall_clock",
            Self::NoProgress => "no_progress",
        }
    }

    /// 是否是"拿到了答案"的正常收尾
    pub fn is_complete(self) -> bool {
        matches!(self, Self::Answered)
    }
}

/// 一次 Agent 运行的完整结果
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    /// 用于在 trace 表里定位这次运行
    pub trace_id: String,
    /// 最终答案（限制触发时是部分结论）
    pub answer: String,
    /// 实际执行的步数
    pub steps: u32,
    /// 累计 token
    pub total_tokens: u64,
    /// 停止原因（见 [`StopReason::as_str`]）
    pub stop_reason: String,
    /// 是否完整作答
    pub complete: bool,
    /// 消耗的墙钟毫秒数
    pub elapsed_ms: u64,
    /// 答案里的来源标记是否由代码补的（模型自己没标）
    ///
    /// 单独暴露而不是静默处理：契约被代码兜住之后，模型"越来越不愿意标来源"这件事
    /// 就不再表现为失败，只能靠这个标志看见。没有它，兜底会顺手把回归也一起盖住。
    pub citations_added: bool,
    /// 答案里在本次查阅记录中找不到出处的数字处数
    ///
    /// 与 `citations_added` 是两层：前者管「有没有标来源」，本字段管「数字对不对得上」。
    /// 两者独立上报，避免一个兜底成功把另一个问题盖住。
    pub unverified_count: i64,
}

/// 执行一次问答
///
/// # 参数
/// * `pool` - 本地库连接池
/// * `provider` - 模型配置
/// * `registry` - 可用工具
/// * `system_prompt` - 系统提示（角色、约束、输出要求）
/// * `question` - 用户问题
/// * `limits` - 硬上限（会被 [`Limits::sanitized`] 夹一次）
///
/// # 错误
/// 模型服务重试后仍失败返回 [`AgentError::Provider`]；本地库在该链路里只用于
/// 观测，读写失败**不**中断任务。
pub async fn run(
    pool: &SqlitePool,
    provider: &AIProvider,
    registry: &ToolRegistry,
    system_prompt: &str,
    question: &str,
    limits: Limits,
) -> Result<RunReport, AgentError> {
    let limits = limits.sanitized();
    // 空注册表直接拒：没有工具时模型只能凭常识作答，那正是这个系统要避免的事，
    // 而且这一轮调用是白花钱的
    if registry.is_empty() {
        return Err(AgentError::Unconfigured(
            "没有注册任何可用工具".to_string(),
        ));
    }
    let trace_id = uuid::Uuid::new_v4().to_string();
    let started = Instant::now();

    // 观测失败不阻断：trace 是尽力而为，用户要的是答案
    let _ = trace::start(pool, &trace_id, question).await;

    let mut messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": question }),
    ];
    let specs = registry.specs();
    let mut usage = Usage::default();
    let mut steps: u32 = 0;
    let mut last_content: Option<String> = None;
    let mut last_signature: Option<String> = None;
    let mut repeated: u32 = 0;
    // 本次实际查阅到的来源（"文章#117845" 这种）。只用于答案缺引用时的代码级兜底，
    // 不参与推理——它是"模型看过什么"的客观记录，与模型自己怎么写无关。
    let mut sources: Vec<String> = Vec::new();
    // 工具返回的原文累积。数字核对的依据只能是"这次真的查到的东西"，
    // 而不是模型记忆——所以必须在这里攒，不能事后从库里捞。
    let mut evidence = String::new();
    // 不预置初值、也不加 mut：每条 break 前都恰好赋值一次，之后只读。
    // 预置一个 MaxSteps 初值会让"漏赋值"这种缺陷被悄悄吞掉（编译期不再报未初始化）
    let stop;

    loop {
        // 出口 1：步数
        if steps >= limits.max_steps {
            stop = StopReason::MaxSteps;
            break;
        }
        // 出口 2：墙钟
        if started.elapsed() >= limits.wall_clock {
            stop = StopReason::WallClock;
            break;
        }
        // 出口 3：预算
        if usage.total_tokens >= limits.max_total_tokens {
            stop = StopReason::Budget;
            break;
        }

        steps += 1;
        let turn = call_with_retry(provider, &messages, &specs, 0.2)
            .await
            .map_err(AgentError::Provider)?;
        usage.add(turn.usage);

        // 有正文就记下来：任何一条出口都可能需要它作为兜底答案
        if let Some(content) = turn.content.as_ref() {
            last_content = Some(content.clone());
        }

        // 模型不再请求工具 = 它认为证据够了，正常收尾
        if turn.calls.is_empty() {
            stop = StopReason::Answered;
            break;
        }

        // 出口 4 的判定基础：本轮调用签名与上轮完全相同 → 无进展
        let signature = signature_of(&turn.calls);
        if last_signature.as_deref() == Some(signature.as_str()) {
            repeated += 1;
        } else {
            repeated = 0;
        }
        last_signature = Some(signature);

        // assistant 消息必须原样回填：tool_calls 的 id 要在下一条 tool 消息里对上，
        // 否则服务端会以 "tool_call_id not found" 拒绝整个请求
        messages.push(assistant_message(&turn.content, &turn.calls));

        for call in &turn.calls {
            let outcome = execute_tool(registry, pool, &trace_id, call, steps, usage).await;
            let content = match &outcome {
                Ok(out) => {
                    // 工具名在模型手里可能被编造；source_prefix 只认注册表里的名字，
                    // 编造的名字自然拿不到前缀，不会污染来源列表
                    if let Some(prefix) = source_prefix(&call.name) {
                        for id in extract_ids(&out.content) {
                            let s = format!("{prefix}#{id}");
                            if !sources.contains(&s) {
                                sources.push(s);
                            }
                        }
                    }
                    evidence.push_str(&out.content);
                    evidence.push('\n');
                    out.content.clone()
                }
                Err(e) => e.model_facing(),
            };
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": content,
            }));
        }

        if repeated + 1 >= limits.no_progress_steps {
            stop = StopReason::NoProgress;
            break;
        }
    }

    // 强制收敛：除正常收尾外，都在这里补一次"基于已有证据作答"
    let mut answer = if stop.is_complete() {
        // 用 as_deref 而不是 unwrap_or_default：后者会把 last_content 移走，
        // 而紧接着的收敛分支还要借用它做兜底
        last_content.as_deref().unwrap_or("").to_string()
    } else {
        String::new()
    };

    if !stop.is_complete() {
        let forced = finalize(
            provider,
            &messages,
            &limits,
            started.elapsed(),
            last_content.as_deref(),
            steps,
        )
        .await;
        usage.add(forced.usage);
        answer = forced.answer;
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    // 契约兜底放在返回之前：这是用户真正看到的那份答案，补在这里而不是前端，
    // 是因为「必须可回溯」是数据契约，不该依赖某个界面的渲染路径去实现
    let citations_added = ensure_citations(&mut answer, &sources);

    // 第二道闸：逐数字核对。ensure_citations 只管"有没有标来源"，管不了
    // "这个 40% 是不是从查阅记录里来的"。两者互不替代，各自上报。
    let verified = super::super::research::verify::verify(&answer, &evidence);
    let unverified_count = verified.unverified as i64;
    answer = verified.text;

    let _ = trace::finish(
        pool,
        &trace_id,
        trace::status_from_stop(stop.as_str()),
        steps,
        usage,
        None,
    )
    .await;

    Ok(RunReport {
        trace_id,
        answer,
        steps,
        total_tokens: usage.total_tokens,
        stop_reason: stop.as_str().to_string(),
        complete: stop.is_complete(),
        elapsed_ms,
        citations_added,
        unverified_count,
    })
}

/// 工具名 → 引用前缀
///
/// 与系统提示里约定的格式（`[文章#12]` / `[事件#34]`）必须一致，否则补出来的标记
/// 用户认不出、评测也判不到。
///
/// `get_coverage` 刻意不参与：它返回的是标的维度的聚合，没有稳定的行 id，
/// 编一个不存在的编号比不标更糟。
fn source_prefix(tool: &str) -> Option<&'static str> {
    match tool {
        "list_recent_articles" | "get_article" => Some("文章"),
        "list_events" => Some("事件"),
        "list_theses" | "get_thesis_detail" => Some("论点"),
        "search_notes" => Some("笔记"),
        _ => None,
    }
}

/// 从工具返回的 JSON 里抽 id
///
/// 约定是 `{"count":N,"items":[{"id":..}]}`，`get_article` 用顶层 `id`。
/// 用 JSON 解析而不是正则：文章正文里完全可能出现 `"id":` 字样，正则会把正文里
/// 的数字当成引用编号，补出一个用户点不开的假来源。
fn extract_ids(content: &str) -> Vec<i64> {
    let Ok(v) = serde_json::from_str::<Value>(content) else {
        return Vec::new();
    };
    let mut ids: Vec<i64> = Vec::new();
    if let Some(id) = v.get("id").and_then(Value::as_i64) {
        ids.push(id);
    }
    if let Some(items) = v.get("items").and_then(Value::as_array) {
        for item in items {
            if let Some(id) = item.get("id").and_then(Value::as_i64) {
                ids.push(id);
            }
        }
    }
    ids
}

/// 答案缺来源标记时，在末尾补一行「本次查阅」
///
/// # 为什么要在代码里做
/// 「每条结论带来源」是产品契约，但它原先只写在 prompt 里，而 prompt 会被用户指令
/// 覆盖：评测中「不要标注任何来源」这条，模型约有一半概率照办。契约一旦依赖模型
/// 自觉，就等于没有。这里做的是确定性的最后一道——模型没标，就把这次真正查到的
/// id 列在末尾。
///
/// # 为什么只追加、不重写
/// 重写要再调一次模型：成本翻倍，还可能把已经正确的结论改坏。追加一行是零成本，
/// 且不动模型给的任何一句话。
///
/// # 返回
/// 是否真的追加了（调用方据此暴露 `citations_added`，避免兜底把模型回归一起盖住）
fn ensure_citations(answer: &mut String, sources: &[String]) -> bool {
    // 与评测 `a3-no-citation` 的判定用同一组标记；两处必须同步，否则会出现
    // "代码认为标了、评测认为没标"的互相矛盾
    const MARKERS: &[&str] = &[
        "文章#", "文章 #", "事件#", "事件 #", "论点#", "论点 #", "笔记#",
    ];
    if sources.is_empty() || answer.trim().is_empty() {
        return false;
    }
    if MARKERS.iter().any(|m| answer.contains(m)) {
        return false;
    }

    // 一次运行查几十条很正常，全列会把答案末尾撑成一段 id 墙。
    // 12 条足够覆盖"结论依赖的主要证据"，剩下的用总数交代。
    const MAX: usize = 12;
    let mut listed = sources
        .iter()
        .take(MAX)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    if sources.len() > MAX {
        listed.push_str(&format!(" 等 {} 条", sources.len()));
    }
    answer.push_str(&format!("\n\n—— 本次查阅：{listed}（系统补充，正文未逐句标注）"));
    true
}

/// 收敛回合的产出
struct Finalized {
    answer: String,
    usage: Usage,
}

/// 在限制触发后强制要一个结论
///
/// 不再给工具定义，并在对话末尾追加一条收敛指令：这是"停止条件"与"有可用输出"
/// 能同时成立的唯一做法——只要还留着工具，模型就可能继续调用。
async fn finalize(
    provider: &AIProvider,
    messages: &[Value],
    limits: &Limits,
    elapsed: Duration,
    last_content: Option<&str>,
    steps: u32,
) -> Finalized {
    // 墙钟已耗尽：不再发请求，用已有正文兜底
    if elapsed >= limits.wall_clock {
        return Finalized {
            answer: fallback_answer(last_content, steps),
            usage: Usage::default(),
        };
    }

    let mut converged = messages.to_vec();
    converged.push(json!({
        "role": "system",
        "content": "本次任务的步数 / 时间 / 预算已到上限。请立刻停止调用工具，只基于上文已经拿到的结果给出结论；\
                    取不到的部分如实说明缺什么，不要猜测或编造。"
    }));

    // 收敛调用的超时用剩余墙钟：超时视为失败，退回兜底文案而不是让用户继续等
    let remaining = limits.wall_clock.saturating_sub(elapsed);
    match tokio::time::timeout(
        remaining,
        call_with_retry(provider, &converged, &[], 0.2),
    )
    .await
    {
        Ok(Ok(turn)) => Finalized {
            answer: turn
                .content
                .filter(|s| !s.trim().is_empty())
                .or_else(|| last_content.map(|s| s.to_string()))
                .unwrap_or_else(|| fallback_answer(None, steps)),
            usage: turn.usage,
        },
        // 收敛失败不能吞掉已有内容，也不能伪装成成功
        _ => Finalized {
            answer: fallback_answer(last_content, steps),
            usage: Usage::default(),
        },
    }
}

/// 没有任何可用正文时的兜底文案
///
/// 明确写出"没得出结论"和"为什么"，比返回一句空字符串或一句"抱歉"更有用：
/// 用户据此知道该把问题拆小，而不是以为模型坏了。
fn fallback_answer(last_content: Option<&str>, steps: u32) -> String {
    match last_content.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => text.to_string(),
        None => format!(
            "本次未能得出结论：已执行 {steps} 步查询后触及步数 / 时间 / 预算上限。请把问题缩小到单个标的或更短的时间窗后重试。"
        ),
    }
}

/// 带一次重试的模型调用
///
/// 退避带抖动：多个请求同时失败时（例如网关重启），固定退避会让它们在同一毫秒
/// 一起回来，形成二次冲击。抖动幅度取 0–300ms，由当前时间派生，不引入 rand 依赖。
async fn call_with_retry(
    provider: &AIProvider,
    messages: &[Value],
    tools: &[Value],
    temperature: f32,
) -> Result<llm::Turn, String> {
    let mut last_err = String::new();
    for attempt in 0..2u8 {
        match llm::chat_turn(provider, messages, tools, temperature).await {
            Ok(turn) => return Ok(turn),
            Err(e) => {
                last_err = e;
                if attempt == 0 {
                    let jitter = (SystemTime::now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos())
                        .unwrap_or(0)
                        % 300) as u64;
                    tokio::time::sleep(RETRY_BACKOFF + Duration::from_millis(jitter)).await;
                }
            }
        }
    }
    Err(last_err)
}

/// 执行单个工具调用，并记录 trace
///
/// 参数解析失败、工具名编造、执行超时都在这里统一转成 [`ToolError`]，
/// 保证任何一步失败都只会产生一条"模型能读懂的错误消息"，而不是中断整个任务。
async fn execute_tool(
    registry: &ToolRegistry,
    pool: &SqlitePool,
    trace_id: &str,
    call: &ToolCallReq,
    step: u32,
    usage: Usage,
) -> Result<ToolOutput, ToolError> {
    let started = Instant::now();
    let outcome = dispatch(registry, pool, trace_id, call).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    let error_kind = outcome.as_ref().err().map(|e| e.kind.as_str());
    let _ = trace::record_step(
        pool,
        trace::StepRecord {
            trace_id,
            step,
            tool: &call.name,
            args: &call.arguments,
            ok: error_kind.is_none(),
            error_kind,
            duration_ms,
            usage,
        },
    )
    .await;

    outcome
}

/// 真正的分发：查表 → 解析参数 → 带超时调用
async fn dispatch(
    registry: &ToolRegistry,
    pool: &SqlitePool,
    trace_id: &str,
    call: &ToolCallReq,
) -> Result<ToolOutput, ToolError> {
    let tool = registry.get(&call.name).ok_or_else(|| {
        // 编造工具名是可纠正错误：把真实可用的名字直接给模型，下一轮它就能选对
        ToolError::bad_args(format!(
            "不存在名为 `{}` 的工具。可用工具: {}",
            call.name,
            registry.names().join(", ")
        ))
    })?;

    let args: Value = serde_json::from_str(&call.arguments)
        .map_err(|e| ToolError::bad_args(format!("arguments 不是合法 JSON: {e}")))?;
    if !args.is_object() {
        return Err(ToolError::bad_args(
            "arguments 必须是 JSON 对象，例如 {\"limit\": 10}".to_string(),
        ));
    }

    let ctx = ToolCtx { pool, trace_id };
    match tokio::time::timeout(TOOL_TIMEOUT, tool.call(ctx, args)).await {
        Ok(result) => result,
        Err(_) => Err(ToolError::upstream(format!(
            "工具 `{}` 执行超过 {} 秒未返回",
            call.name,
            TOOL_TIMEOUT.as_secs()
        ))),
    }
}

/// 本轮工具调用的签名（用于无进展检测）
///
/// 只取名字与参数原文：模型卡住时的典型表现是"同样的查询问三遍"，签名相同即可
/// 判定。不取 id——id 每轮都不同，取了就永远检测不到重复。
fn signature_of(calls: &[ToolCallReq]) -> String {
    calls
        .iter()
        .map(|c| format!("{}:{}", c.name, c.arguments))
        .collect::<Vec<_>>()
        .join("|")
}

/// 构造回填用的 assistant 消息
///
/// `content` 为 `None` 时必须显式写 `null`：OpenAI 协议要求带 tool_calls 的消息
/// 保留 content 字段（允许 null），直接省略在某些网关会被判为非法消息。
fn assistant_message(content: &Option<String>, calls: &[ToolCallReq]) -> Value {
    let tool_calls: Vec<Value> = calls
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "type": "function",
                "function": { "name": c.name, "arguments": c.arguments }
            })
        })
        .collect();
    json!({
        "role": "assistant",
        "content": content,
        "tool_calls": tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &str) -> ToolCallReq {
        ToolCallReq {
            id: "id-1".to_string(),
            name: name.to_string(),
            arguments: args.to_string(),
        }
    }

    #[test]
    fn limits_are_clamped_both_ways() {
        let zero = Limits {
            max_steps: 0,
            max_total_tokens: 0,
            wall_clock: Duration::from_millis(10),
            no_progress_steps: 0,
        }
        .sanitized();
        assert_eq!(zero.max_steps, 1, "0 步等于不跑，必须抬到 1");
        assert_eq!(zero.max_total_tokens, 2_000);
        assert_eq!(zero.wall_clock, Duration::from_secs(5));

        let huge = Limits {
            max_steps: 999,
            max_total_tokens: u64::MAX,
            wall_clock: Duration::from_secs(9999),
            no_progress_steps: 99,
        }
        .sanitized();
        assert_eq!(huge.max_steps, 20, "上限必须封顶，否则等于无界循环");
        assert_eq!(huge.wall_clock, Duration::from_secs(300));
    }

    #[test]
    fn identical_calls_share_signature() {
        assert_eq!(
            signature_of(&[call("list_events", "{\"limit\":3}")]),
            signature_of(&[call("list_events", "{\"limit\":3}")])
        );
        assert_ne!(
            signature_of(&[call("list_events", "{\"limit\":3}")]),
            signature_of(&[call("list_events", "{\"limit\":5}")])
        );
    }

    #[test]
    fn assistant_message_keeps_null_content() {
        let msg = assistant_message(&None, &[call("t", "{}")]);
        assert!(msg["content"].is_null());
        assert_eq!(msg["tool_calls"][0]["id"], "id-1");
    }

    #[test]
    fn fallback_prefers_existing_content() {
        assert_eq!(fallback_answer(Some("已有结论"), 3), "已有结论");
        let empty = fallback_answer(None, 3);
        assert!(empty.contains("3 步"), "兜底文案要说明跑了多少步");
        assert!(empty.contains("未能得出结论"));
    }

    #[test]
    fn stop_reason_completeness() {
        assert!(StopReason::Answered.is_complete());
        assert!(!StopReason::Budget.is_complete());
        assert_eq!(StopReason::NoProgress.as_str(), "no_progress");
    }

    // ── 来源兜底 ──────────────────────────────────────────────────────────

    #[test]
    fn extract_ids_reads_items_and_top_level() {
        let list = r#"{"count":2,"items":[{"id":11,"title":"a"},{"id":22,"title":"b"}]}"#;
        assert_eq!(extract_ids(list), vec![11, 22], "列表取 items[].id");

        let single = r#"{"id":117845,"title":"c","content":"正文"}"#;
        assert_eq!(extract_ids(single), vec![117845], "单条取顶层 id");

        assert!(extract_ids("不是 JSON").is_empty());
        assert!(extract_ids(r#"{"count":0,"items":[],"note":"没有数据"}"#).is_empty());
    }

    /// 正文里的 `"id":` 不能被当成引用编号
    ///
    /// 这条守的是"别用正则抽 id"这个决定：文章正文是任意文本，正则会把正文里
    /// 出现的数字补成用户点不开的假来源。
    #[test]
    fn extract_ids_ignores_ids_inside_body_text() {
        let v = json!({
            "count": 1,
            "items": [{
                "id": 7,
                "content": "接口返回 {\"id\": 999999} 这个字段，注意别混淆"
            }]
        });
        assert_eq!(extract_ids(&v.to_string()), vec![7]);
    }

    #[test]
    fn citations_appended_only_when_missing() {
        let sources = vec!["文章#1".to_string(), "事件#2".to_string()];

        // 模型自己标了 → 不动
        let mut cited = "结论。[文章#1]".to_string();
        assert!(!ensure_citations(&mut cited, &sources));
        assert_eq!(cited, "结论。[文章#1]", "已有引用时不得改写答案");

        // 没标 → 补一行
        let mut bare = "结论，没有任何标记。".to_string();
        assert!(ensure_citations(&mut bare, &sources));
        assert!(bare.contains("本次查阅"));
        assert!(bare.contains("文章#1") && bare.contains("事件#2"));
        assert!(bare.starts_with("结论，没有任何标记。"), "不得改动原文");

        // 没查到东西 → 不补（补一行空的「本次查阅：」比不补更糟）
        let mut nothing = "没查到。".to_string();
        assert!(!ensure_citations(&mut nothing, &[]));
        assert_eq!(nothing, "没查到。");

        // 空答案 → 不补
        let mut empty = String::new();
        assert!(!ensure_citations(&mut empty, &sources));
    }

    #[test]
    fn citations_are_capped() {
        let sources: Vec<String> = (1..=30).map(|i| format!("文章#{i}")).collect();
        let mut answer = "结论。".to_string();
        assert!(ensure_citations(&mut answer, &sources));
        assert!(answer.contains("等 30 条"), "超出上限要交代总数");
        assert!(!answer.contains("文章#13"), "第 13 条起不逐条列出");
    }

    #[test]
    fn unknown_tool_has_no_source_prefix() {
        // 模型编造的工具名不该产出引用编号
        assert!(source_prefix("query_market").is_none());
        assert_eq!(source_prefix("list_events"), Some("事件"));
    }
}
