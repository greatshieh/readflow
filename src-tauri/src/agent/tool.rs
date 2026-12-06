//! 工具抽象与注册表
//!
//! # 为什么不用 `async-trait`
//! 引入一个只为了省 `Pin<Box<...>>` 的依赖不划算：工具数量在 10 个量级，
//! 手写签名多出来的样板一次就写完了，而新增依赖要跟着 Cargo.lock 一起进版本控制，
//! 还要在离线环境重新拉包。Rust 的 `async fn in trait` 虽然已稳定，但 `dyn` 不兼容，
//! 而注册表恰恰需要 `dyn` 才能做到"加工具不改调用方"。
//!
//! # 为什么工具签名里要带 `ToolCtx`
//! 工具需要数据库连接池。把 pool 塞进每个工具结构体也行，但那会让
//! "注册工具"变成"先建连接池再建工具"，注册表只能在 init_db 之后构造，单测就得多起一个库。
//! 传 ctx 让工具保持无状态：注册表可以在任何时刻构造，测试里换一个内存池即可。

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::error::ToolError;

/// 工具执行上下文
///
/// 借用而非持有：一次调用结束 ctx 就失效，工具因此不可能把连接池偷偷存下来
/// 跨请求复用（那会让"换库重跑测试"变成全局副作用）。
///
/// `trace_id` 只在提案类工具里用得上（写提案时要记"是哪次运行提的"），但放在
/// ctx 上而不是单独传参：工具接口签名一旦按工具分叉，注册表就无法统一分发。
pub struct ToolCtx<'a> {
    /// 本地数据库连接池
    pub pool: &'a SqlitePool,
    /// 本次运行的标识（测试里给固定串）
    pub trace_id: &'a str,
}

/// 工具返回给模型的内容
///
/// `content` 必须是**字符串**：OpenAI 协议的 `tool` 消息只接受字符串，结构化数据
/// 要由工具自己序列化成 JSON 文本。这里不做自动序列化，是为了让工具能控制
/// 输出形态（带 count 的包装对象 vs 裸数组）——模型对前者的解析稳定性更高。
#[derive(Debug)]
pub struct ToolOutput {
    /// 回填给模型的 JSON 文本
    pub content: String,
}

impl ToolOutput {
    /// 用已序列化好的 JSON 文本构造
    pub fn json(content: String) -> Self {
        Self { content }
    }

    /// 把可序列化值包装成 `{"count": n, "items": [...]}` 形态
    ///
    /// 统一带 `count` 的理由：模型判断"是否已经拿全数据"靠的就是这个数字，
    /// 只给裸数组时它会把截断当成全集，然后基于不完整证据下结论。
    pub fn list<T: serde::Serialize>(items: Vec<T>) -> Result<Self, ToolError> {
        let count = items.len();
        serde_json::to_string(&json!({ "count": count, "items": items }))
            .map(Self::json)
            .map_err(|e| ToolError::internal(format!("序列化工具结果失败: {e}")))
    }
}

/// 一次工具调用的未来类型
///
/// 生命周期 `'a` 与 [`ToolCtx`] 对齐：未来里可以借用 ctx 的池，但不能比它活得久。
pub type ToolFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ToolOutput, ToolError>> + Send + 'a>>;

/// 工具的对外描述
///
/// 这三项直接决定模型会不会正确选择工具，因此都属于"prompt 资产"，改动要当成
/// prompt 变更对待（改完必须跑评测集），而不是普通重构。
pub struct ToolSpec {
    /// 工具名：必须能自解释（`list_recent_articles` 优于 `query`）
    pub name: String,
    /// 何时该用、何时不该用、返回什么——写清边界，模型才不会滥用
    pub description: String,
    /// 参数 JSON Schema
    pub parameters: Value,
}

impl ToolSpec {
    /// 组装成 OpenAI `tools` 数组里的一项
    pub fn to_openai(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            }
        })
    }
}

/// 一个可被模型调用的工具
pub trait Tool: Send + Sync {
    /// 工具描述（每次调用都会取一次，实现里不要做重活）
    fn spec(&self) -> ToolSpec;

    /// 执行一次调用
    ///
    /// # 参数
    /// * `ctx` - 连接池与 trace 标识
    /// * `args` - 模型给出的参数（已由调用方确认是 JSON 对象，但字段不保证合法）
    ///
    /// # 错误
    /// 参数问题返回 [`ToolError::bad_args`]，无数据返回 [`ToolError::not_found`]，
    /// 其余按 [`super::error::ToolErrorKind`] 分类。**不要**在这里返回 `String`：
    /// 分类信息丢失后模型无法自行纠偏。
    fn call<'a>(&'a self, ctx: ToolCtx<'a>, args: Value) -> ToolFuture<'a>;
}

/// 工具注册表
///
/// 刻意保持"追加即注册"的扁平结构：工具数 ≤ 12 时扁平最优；超过 12 个再引入
/// 分组与两级路由（届时改本结构，调用方不动）。
pub struct ToolRegistry {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolRegistry {
    /// 空注册表
    pub fn new() -> Self {
        Self { tools: Vec::new() }
    }

    /// 注册一个工具
    ///
    /// # 错误
    /// 名字重复时返回错误。重名必须在这里拦下：模型按名字选工具，两个同名工具
    /// 的结果是"永远只有一个被调用"，而且不报错——排查成本极高。
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let name = tool.spec().name;
        if self.tools.iter().any(|t| t.spec().name == name) {
            return Err(format!("工具名重复: {name}"));
        }
        self.tools.push(tool);
        Ok(())
    }

    /// 是否为空（空注册表由循环直接拒绝，不白烧一次模型调用）
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// 按名字取工具
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.spec().name == name).cloned()
    }

    /// 全部工具的 OpenAI `tools` 数组
    pub fn specs(&self) -> Vec<Value> {
        self.tools.iter().map(|t| t.spec().to_openai()).collect()
    }

    /// 全部工具名（用于"模型编造工具名"时的纠正提示）
    pub fn names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.spec().name).collect()
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}
