//! Agent 工具层的结构化错误
//!
//! # 为什么不用项目通用的 `Result<_, String>`
//! 项目其余模块一律把错误压成一句中文，那是**给人看**的，够用且一致。但 Agent 的
//! 错误要交给模型判断下一步：`NotFound` 应该换查询条件，`BadArgs` 应该改参数，
//! 该放弃的应该放弃并请用户处理。全部拍平成一句话，模型只能拿同样的参数重试，
//! 直到把 max_steps 刷满——这是 Agent 最常见的失控形态，且表象是"模型很笨"。
//!
//! 所以这里保留**错误种类**，并由 [`ToolError::model_facing`] 把种类翻译成
//! 模型能照做的动作建议。种类是给机器的，message 是给人的，两者不混。

use std::fmt;

/// 工具错误的分类
///
/// 分类依据不是"谁抛的异常"，而是"模型下一步该做什么"。每个分支对应一种不同的
/// 处置动作，缺一种模型就会在那一类失败上原地打转。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolErrorKind {
    /// 参数不合法：字段缺失、类型不符、取值越界、JSON 解析失败
    BadArgs,
    /// 查询合法但没命中数据（空结果 / 指定的 ID 不存在）
    NotFound,
    /// 依赖暂不可用：数据库忙、外部服务超时、上游 5xx
    UpstreamDown,
    /// 未预料到的内部错误（代码缺陷、序列化失败）
    Internal,
}

impl ToolErrorKind {
    /// 落库用的稳定标识
    ///
    /// 刻意用英文小写下划线而不是中文：这列会被聚合统计（"哪类错误最多"），
    /// 中文标签改一次文案就让历史数据对不上。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadArgs => "bad_args",
            Self::NotFound => "not_found",
            Self::UpstreamDown => "upstream_down",
            Self::Internal => "internal",
        }
    }

    /// 给模型的下一步动作建议
    ///
    /// 每条都必须包含"别这么做"和"该这么做"两部分。只写"失败了"，模型会照原样重试；
    /// 只写"请换个参数"，模型可能换个同样无效的参数。约束要具体到可执行。
    pub fn hint(self) -> &'static str {
        match self {
            Self::BadArgs => {
                "参数不合法。请检查字段名拼写与取值范围后修正参数再调用，不要用完全相同的参数重试。"
            }
            Self::NotFound => {
                "没有查到数据。请放宽条件（缩小 since_days、去掉筛选关键词）或改用其他工具，不要原样重试。"
            }
            Self::UpstreamDown => {
                "依赖暂不可用。可以换一个工具继续，或在最终回答中如实说明这项数据暂时取不到，不要反复重试同一工具。"
            }
            Self::Internal => {
                "工具内部错误。若再次失败请放弃该工具，并在最终回答中说明这项结果不可用，不要用同样参数重试。"
            }
        }
    }
}

/// 一次工具调用失败的结构化描述
#[derive(Debug, Clone)]
pub struct ToolError {
    /// 错误种类，决定模型下一步动作
    pub kind: ToolErrorKind,
    /// 人读的细节（含具体的字段名、ID、原始错误）
    pub message: String,
}

impl ToolError {
    /// 构造任一分类的错误
    ///
    /// # 参数
    /// * `kind` - 错误种类
    /// * `message` - 具体原因（写清楚哪个参数 / 哪个 ID 出了问题）
    pub fn new(kind: ToolErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// 参数错误（字段缺失 / 类型不符 / JSON 解析失败）
    pub fn bad_args(message: impl Into<String>) -> Self {
        Self::new(ToolErrorKind::BadArgs, message)
    }

    /// 查询合法但没有数据
    ///
    /// 首批只读工具刻意不抛它（空结果用 `count: 0` + note 更有利于模型改条件），
    /// 但按 ID 取单条记录的工具（`get_article`）需要它来区分"没有"和"出错"。
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ToolErrorKind::NotFound, message)
    }

    /// 依赖暂不可用
    pub fn upstream(message: impl Into<String>) -> Self {
        Self::new(ToolErrorKind::UpstreamDown, message)
    }

    /// 内部错误
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ToolErrorKind::Internal, message)
    }

    /// 转成回填进对话的 `tool` 消息内容
    ///
    /// 格式固定为「分类 + 细节 + 建议」三行：模型对结构化前缀的遵循度明显高于
    /// 自由文本，而"建议"必须与分类同源，不能由调用点各自手写——手写就会漂移，
    /// 漂移的后果是同类错误在不同工具上得到互相矛盾的动作指示。
    pub fn model_facing(&self) -> String {
        format!(
            "[错误类型: {}]\n原因: {}\n下一步: {}",
            self.kind.as_str(),
            self.message,
            self.kind.hint()
        )
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for ToolError {}

/// Agent 运行级错误（区别于单个工具的可恢复错误）
///
/// 这里只放**整个任务无法继续**的情形。预算耗尽、步数用尽、墙钟超时不属于错误——
/// 它们是"有界自主"的正常出口，走 `runner::StopReason` 返回部分结果，
/// 让用户至少拿到已经查到的证据。把它们建模成 Err，前端就只能显示一个红叉。
///
/// 本地库读写失败也不在此列：该链路只用于 trace 观测，写失败刻意静默
/// （观测是尽力而为，不该让用户拿不到答案）。
#[derive(Debug)]
pub enum AgentError {
    /// 模型服务不可用（重试后仍失败）
    Provider(String),
    /// 提供商标识未配置、配置不完整，或工具集为空
    Unconfigured(String),
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider(m) => write!(f, "模型服务不可用：{m}"),
            Self::Unconfigured(m) => write!(f, "配置不完整：{m}"),
        }
    }
}

impl std::error::Error for AgentError {}
