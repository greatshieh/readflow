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
/// `content` 必须是字符串：OpenAI 协议的 `tool` 消息只接受字符串，结构化数据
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

/// 工具权限等级
///
/// 三层校验的类型层：`Execute` 在 U1/U2 的 L1 视图里不出现，且构造期断言
/// 默认注册表不含任何 `Execute` 工具——模型不得直改业务表，从类型上不可表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// 只读查询
    Read,
    /// 只写 `agent_proposals`，须用户确认才落业务表
    Propose,
    /// 受控执行（异步 job 入口，须计划卡确认）
    Execute,
    /// 通用本地执行（仅对话路径注入，受目录与命令白名单约束，可审计撤销）
    LocalExec,
}

/// 工具副作用边界
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideEffects {
    #[default]
    None,
    /// 写待确认提案表
    Proposal,
    /// 入队异步 job
    JobQueue,
    /// 本地文件/命令执行，留备份与撤销记录
    LocalAction,
}

/// 工具执行成本提示
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CostHint {
    #[default]
    Low,
    Medium,
    High,
}

/// 工具的对外描述
///
/// 前三项直接决定模型会不会正确选择工具，属于"prompt 资产"，改动要当成
/// prompt 变更对待（改完必须跑评测集），而不是普通重构。
/// 后四项是 UI 权限标签与分发校验的元数据，不发送给模型。
pub struct ToolSpec {
    /// 工具名：必须能自解释（`list_recent_articles` 优于 `query`）
    pub name: String,
    /// 何时该用、何时不该用、返回什么——写清边界，模型才不会滥用
    pub description: String,
    /// 参数 JSON Schema
    pub parameters: Value,
    /// 权限等级（注册时按工具名强制派生，防止漏标）
    pub permission: Permission,
    /// 副作用边界
    pub side_effects: SideEffects,
    /// 成本提示
    pub cost_hint: CostHint,
    /// 界面显示的视图标签
    pub view: &'static str,
}

impl Default for ToolSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            parameters: Value::Null,
            permission: Permission::Read,
            side_effects: SideEffects::None,
            cost_hint: CostHint::Low,
            view: "通用",
        }
    }
}

impl ToolSpec {
    /// 按工具名强制派生权限与副作用，杜绝新增工具漏标成只读
    pub fn derive_meta(&mut self) {
        let name = self.name.as_str();
        if name.starts_with("propose_") {
            self.permission = Permission::Propose;
            self.side_effects = SideEffects::Proposal;
            self.cost_hint = CostHint::Low;
            self.view = "提案";
        } else if name.starts_with("start_") && name.ends_with("_job") {
            self.permission = Permission::Execute;
            self.side_effects = SideEffects::JobQueue;
            self.cost_hint = CostHint::High;
            self.view = "任务";
        } else if matches!(name, "local_write" | "local_edit" | "local_exec" | "local_mkdir") {
            self.permission = Permission::LocalExec;
            self.side_effects = SideEffects::LocalAction;
            self.cost_hint = CostHint::Medium;
            self.view = "执行";
        } else {
            self.permission = Permission::Read;
            self.side_effects = SideEffects::None;
            self.cost_hint = if name.starts_with("scan_") || name.starts_with("coverage_") {
                CostHint::Medium
            } else {
                CostHint::Low
            };
            self.view = "检索";
        }
    }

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

/// 工具元数据（供 UI 权限标签与分发校验）
#[derive(Debug, Clone)]
#[allow(dead_code)] // 元数据由 derive_meta 统一填充，供后续 UI / 审计消费
pub struct ToolMeta {
    pub name: String,
    pub permission: Permission,
    pub side_effects: SideEffects,
    pub cost_hint: CostHint,
    pub view: &'static str,
}

/// 一个可被模型调用的工具
pub trait Tool: Send + Sync {
    /// 工具描述（每次调用都会取一次，实现里不要做重活）
    fn spec(&self) -> ToolSpec;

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

    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let mut spec = tool.spec();
        spec.derive_meta();
        let name = spec.name.clone();
        if self.tools.iter().any(|t| t.spec().name == name) {
            return Err(format!("工具名重复: {name}"));
        }
        self.tools.push(tool);
        Ok(())
    }

    /// 工具元数据列表（UI 权限标签与分发校验用）
    pub fn metas(&self) -> Vec<ToolMeta> {
        self.tools
            .iter()
            .map(|t| {
                let mut s = t.spec();
                s.derive_meta();
                ToolMeta {
                    name: s.name,
                    permission: s.permission,
                    side_effects: s.side_effects,
                    cost_hint: s.cost_hint,
                    view: s.view,
                }
            })
            .collect()
    }

    /// 构造期断言：L1 默认视图不得含 Execute 工具（不得直写业务表）
    pub fn assert_no_execute(&self) -> Result<(), String> {
        if let Some(m) = self.metas().iter().find(|m| m.permission == Permission::Execute) {
            return Err(format!("L1 注册表不得包含 Execute 工具: {}", m.name));
        }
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
