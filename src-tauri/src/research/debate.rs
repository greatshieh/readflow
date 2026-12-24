//! 三席审查：立论 → 质疑 → 裁决
//!
//! # 为什么要角色，但不要「四个 Agent」
//! 参考实现（TradingAgents-astock / ai-berkshire）里最抓人的是分角色。但这几套方法
//! 其实是一条师承链，不是四个独立学派：彼此有师生关系，也有资产受托关系。
//! 它们问的问题大量重合（能力圈、生意模式、管理层、安全边际、长期），做成四份
//! 独立分析只会得到四份相似答案换四种语气，与"四路并行读同一批文章"是同一个毛病。
//!
//! 所以这里按维度分工，四套检查清单去掉人名、只留维度名（管理层 / 反过来想 /
//! 生意还是故事 / 终局）。写成人名会让读者以为那是具名者的意见，而库里没有价格
//! 序列，任何看起来像"名人的估值判断"的东西都只能是编的；
//! 四个视角各说两句放在裁决者那一次调用的输出里，零额外成本。
//!
//! # 三席的价值来自信息不对称，不是角色数量
//! - 立论者：只看素材，写最强论证 + 编号关键假设
//! - 质疑者：看素材 + 立论全文，逐条打断假设。不许泛泛质疑，每条要锚定素材 id
//!   或显式写「素材缺口」；三态判定里 `insufficient` 是合法答案，这条约束是
//!   防止它编财务数据的主要闸门
//! - 裁决者：看不到素材，只有前两席的对话。给了素材它就会把材料再念一遍然后
//!   和稀泥说"双方都有道理"；只给对话文本，它必须靠逻辑判断谁站得住
//!
//! # 与「找反证」的分工
//! [`super::challenge`] 是一次调用、三视角并列、产出假设清单（发散）；
//! 本模块是三次串行、有对手、产出裁决（收敛）。两者不重叠，也不互相替代。
//!
//! # 硬约束
//! - 三席全部禁止方向性表述，解析后 [`looks_directional`] 再兜一层
//! - 不写业务表：审查记录进 `thesis_debates`（旁路记录，不是台账），
//!   不改论点、不建证据、不建提案
//! - 固定三席，不做自适应轮次（成本不可预测）、不做答辩轮（只推迟结论）

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::ai::{chat_completion, AIProvider};

use super::challenge::{
    allowed_refs, looks_directional, material, one_line, render_material, ChallengeMaterial,
};

/// 立论温度：基于已有素材组织论证，不需要发散
const T_PROPONENT: f32 = 0.3;
/// 质疑温度：要找得到漏洞，需要一点发散；再高就开始编事件
const T_CHALLENGER: f32 = 0.5;
/// 裁决温度：同一份对话重复裁决应当得到同一结论，否则这个功能没有可复现性
const T_JUDGE: f32 = 0.1;

/// 关键假设条数上限（下限定在 3：少于三条通常说明论证本来就是一句话）
const MAX_ASSUMPTIONS: usize = 6;
/// 攻击条数上限
const MAX_ATTACKS: usize = 12;

/// 四个检查视角（顺序固定，前端按此顺序渲染）
///
/// 用维度名而不是人名：这四套清单的价值在四个互相正交的检查面，
/// 人名只说明「这一维谁最较真」。写进产出会让读者以为这是具名者的意见，
/// 而库里没有股价、股本、现金流 —— 任何看起来像「名人的估值判断」都是编的。
const LENSES: &[&str] = &["管理层", "反过来想", "生意还是故事", "终局"];

/// 一条关键假设
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyAssumption {
    /// 编号 `A1..An`，后两席靠它指代
    pub id: String,
    /// 假设本身的陈述
    pub text: String,
    /// 这条如果错，结论怎么塌
    pub if_wrong: String,
}

/// 立论者的产出
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Argument {
    /// 最强论证（分点写）
    pub text: String,
    /// 关键假设
    pub assumptions: Vec<KeyAssumption>,
}

/// 质疑者对一条假设的攻击
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attack {
    /// 针对哪条假设（`A1`）
    pub assumption: String,
    /// 质疑者的初步判断：broken / stands / insufficient
    pub verdict: String,
    /// 具体反驳
    pub detail: String,
    /// 锚定的素材标记（已白名单校验）
    pub refs: Vec<String>,
    /// 怎么验证这条反驳
    pub check: String,
    /// 出处是否全部核对上
    pub traced: bool,
}

/// 立论完全没用到的材料
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Uncovered {
    /// 素材标记
    pub refs: Vec<String>,
    /// 为什么它可能是漏洞
    pub why: String,
}

/// 质疑者的产出
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossExam {
    /// 逐条攻击
    pub attacks: Vec<Attack>,
    /// 未被立论使用的材料
    pub uncovered: Vec<Uncovered>,
    /// 出处编造的条数（编的已剔除）
    pub untraced: i64,
}

/// 裁决者对一条假设的终审
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssumptionVerdict {
    /// 假设编号
    pub id: String,
    /// stands / broken / insufficient
    pub state: String,
    /// 一句话理由
    pub why: String,
}

/// 一个视角的短评
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterView {
    /// 视角名（键名沿用 who：改键会让新旧 payload 结构不一致）
    pub who: String,
    /// 2–3 句
    pub view: String,
}

/// 裁决者的产出
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Judgement {
    /// 每条假设的终审
    pub assumptions: Vec<AssumptionVerdict>,
    /// 还站着的假设条数
    pub legs_left: i64,
    /// 假设总数
    pub legs_total: i64,
    /// 最该补的一条判据
    pub missing_falsifier: String,
    /// 四个视角的短评（键名沿用 masters，已存 payload 里就是这个结构）
    pub masters: Vec<MasterView>,
}

/// 一次完整审查的结果
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebateReport {
    /// 论点 ID
    pub thesis_id: i64,
    /// 模型名（立论席与裁决席）
    pub model: String,
    /// 质疑席实际用的模型名
    ///
    /// 未配置第二模型时与 `model` 相同。单独存一列是为了事后能回答
    /// 「换模型之后剩几条腿」——不记就只能靠记忆比对。
    pub challenger_model: String,
    /// 质疑席是否与立论席同模型
    ///
    /// **不能静默降级**：未配置第二模型时回退到主模型，但这个标志必须一路带到界面。
    /// 否则用户以为跨模型评审在起作用，而实际上质疑者与立论者是同一个模型的两种语气。
    pub same_model: bool,
    /// 第一席
    pub proponent: Argument,
    /// 第二席
    pub challenger: CrossExam,
    /// 第三席
    pub judge: Judgement,
    /// 第一席原文（便于诊断，不展示给用户）
    pub raw_proponent: String,
    /// 第二席原文
    pub raw_challenger: String,
    /// 第三席原文
    pub raw_judge: String,
}

/// 历史审查（只取可对比的字段，不带三轮原文）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebateHistoryItem {
    /// 记录 ID
    pub id: i64,
    /// 模型名
    pub model: String,
    /// 质疑席模型名（空串表示这条记录是加这一列之前存的）
    pub challenger_model: String,
    /// 还站着的假设条数
    pub legs_left: i64,
    /// 假设总数
    pub legs_total: i64,
    /// 一句话裁决
    pub verdict: String,
    /// 时间
    pub created_at: String,
}

// ─── 提示词

fn build_proponent_prompt(m: &ChallengeMaterial) -> String {
    let mut s = String::new();
    s.push_str(
        "你负责**立论**。给定一条已有判断和它的素材。你的任务不是评价它对不对，\
         而是把它最强的版本写出来——像一个认真的多头会怎么论证，然后交出这份论证\
         依赖的关键假设。\n\n",
    );
    s.push_str(&render_material(m));
    s.push_str(
        r#"
## 输出要求

严格输出一个 JSON 对象，不要写任何 JSON 之外的文字或代码围栏：

{"argument":"最强论证，3-4 段，每段一个主谓宾，用分号连接分句","assumptions":[{"id":"A1","text":"这条假设本身","ifWrong":"如果它错了，结论会怎么塌"}]}

规则：
1. 关键假设 3–6 条，按「塌得最彻底」排序。每条必须是**可以被证伪的具体陈述**
   （如「Q3 储能出货同比增长 40%」），不许写成「行业景气持续」这类无法检验的套话。
2. 只用上面素材里的事实。素材支撑不了的地方，在论证里直接写「此处缺材料」，
   不要用常识补齐。**不许编数字、不许编事件、不许替没判过的来源补档位。**
3. 如果素材里已有反证，你的论证必须**正面回应它们**，不许绕开，也不许把它们当支持证据。
4. 只做立论。不要给买卖建议、目标价、涨跌预测，不要写「建议关注风险」这类空话。
5. argument 里不要重复 assumptions 的原文。
"#,
    );
    s
}

fn build_cross_prompt(m: &ChallengeMaterial, arg: &Argument) -> String {
    let mut s = String::new();
    s.push_str(
        "你是**质疑者**。上一位研究员给出了这条判断的最强论证和几条关键假设。\
         你的任务不是重复他，也不是泛泛质疑，而是**逐条打断他的关键假设**。\n\n",
    );
    s.push_str(&render_material(m));

    s.push_str("\n## 立论者的论证\n");
    s.push_str(&arg.text);
    s.push_str("\n\n## 他自认的关键假设\n");
    for a in &arg.assumptions {
        s.push_str(&format!(
            "- {}｜{}｜他的说法：这条错了，{}\n",
            a.id, a.text, a.if_wrong
        ));
    }

    s.push_str(
        r#"
## 检查清单

按四个视角各查一遍。**每一条都要落到下面三态之一**，不许停在「需要更多数据」——
若确实缺材料，必须写清缺的是哪一种材料（哪个指标、哪个期间、哪类公告）。

**① 管理层**
- 这家的管理层有没有做过没兑现的承诺？素材里的事件能对上吗？
- 有没有在当时的热门题材上表态或蹭热点？
- 赚到的钱有多少回到股东手里（分红 / 回购），还是一直在要钱？

**② 反过来想**
- 这条判断反过来是什么？现在有没有证据已经在支持那个反面？
- 它成立需要几个条件同时为真？其中哪几个是这个素材根本判断不了的？
- 素材里有没有「两个来源对同一件事说法不一致」的地方？

**③ 生意还是故事**
- 这条判断描述的是「一门生意在变好」，还是「一个故事在传播」？
- 如果三年不能交易，它还站得住吗（依赖短期催化还是长期结构）？
- 支撑它的关键证据是公告还是转述？来源档顺序：announcement > kol > report > repost；
  空值表示没人判过，**不等于**最低档，也不等于公告。

**④ 终局**
- 十年后这个行业还剩几家？这条判断在那时候还成立吗？
- 它依赖的那个前提（政策 / 技术路线 / 竞争格局），过去三年有没有被推翻过？

## 输出要求

严格输出一个 JSON 对象，不要写任何 JSON 之外的文字或代码围栏：

{"attacks":[{"assumption":"A1","verdict":"broken|stands|insufficient","detail":"针对这条假设的具体反驳，两句话以内","refs":["证据#12","事件#34"],"check":"怎么验证这条反驳，一句可操作的话"}],"uncovered":[{"refs":["文章#56"],"why":"立论完全没用它，它可能推翻论证"}]}

规则：
1. attacks 只针对上面列出的 A1..An，**不许新造假设**；每条假设至少一条攻击。
2. verdict 是你的初步判断：broken（你这条攻击成立，假设被打断）/ stands（攻击站不住，
   假设还立着）/ insufficient（素材不足，判不了——此时 detail 必须写清缺什么）。
3. refs 只能填素材里出现过的标记，写作「证据#12」「事件#34」「文章#56」。**不许编 id**，
   也不许编造素材里没有的数字或事件。素材里没有可引用的就留空数组，
   并在 detail 里写「素材缺口：缺 X」。
4. uncovered 列出素材里存在、但立论完全没使用的材料，最多 4 条。这往往是论证最大的漏洞。
5. 不许给买卖建议、目标价、涨跌预测，不许写「建议关注风险」。
6. detail 里不要重复 assumption 的原文。
"#,
    );
    s
}

fn build_judge_prompt(arg: &Argument, cross: &CrossExam) -> String {
    let mut s = String::new();
    s.push_str(
        "你是**裁决者**。你只看到两段文字：一位研究员的立论，和另一位对他的质疑。\
         你**看不到**他们引用的原始素材——这是有意的：你要判断的是这两段论证本身的逻辑，\
         而不是再去查一遍资料。\n\n",
    );

    s.push_str("## 立论\n");
    s.push_str(&arg.text);
    s.push_str("\n\n## 他自认的关键假设\n");
    for a in &arg.assumptions {
        s.push_str(&format!(
            "- {}｜{}｜若这条错：{}\n",
            a.id, a.text, a.if_wrong
        ));
    }

    s.push_str("\n## 质疑\n");
    if cross.attacks.is_empty() {
        s.push_str("（质疑者没有给出任何针对假设的攻击）\n");
    }
    for at in &cross.attacks {
        s.push_str(&format!(
            "- 针对 {}｜他自评 {}｜{}｜验证方式：{}\n",
            at.assumption,
            at.verdict,
            at.detail,
            if at.check.is_empty() { "未给" } else { &at.check }
        ));
    }
    if !cross.uncovered.is_empty() {
        s.push_str("\n## 立论没用到的材料（质疑者指出）\n");
        for u in &cross.uncovered {
            s.push_str(&format!(
                "- {}｜{}\n",
                if u.refs.is_empty() {
                    "（无出处）".to_string()
                } else {
                    u.refs.join("、")
                },
                u.why
            ));
        }
    }

    s.push_str(
        r#"
## 输出要求

严格输出一个 JSON 对象，不要写任何 JSON 之外的文字或代码围栏：

{"assumptions":[{"id":"A1","state":"stands|broken|insufficient","why":"一句话"}],"legsLeft":2,"legsTotal":3,"missingFalsifier":"最该补的一条判据","masters":[{"who":"管理层","view":"2-3 句"}]}

规则：
1. state 只判三条依据：立论自身是否自相矛盾、质疑是否命中假设的核心、质疑是否只是换了个说法。
   **不看谁说得更漂亮**，也不看谁更长。
2. **不要因为「还需要更多数据」就判 insufficient**。只有质疑明确指出缺的具体材料、
   且那个材料确实决定结论时，才判 insufficient；否则按现有论证质量判 stands 或 broken。
3. 每条假设都必须给判定，不许漏。
4. legsLeft 是判为 stands 的条数，legsTotal 是假设总数。
5. missingFalsifier 必须是**可观测的条件**（如「Q4 储能出货同比转负」），
   不许写「注意行业风险」这类无法检验的话，也不许给买卖建议、目标价、涨跌预测。
6. masters 固定四个视角，顺序为：管理层、反过来想、生意还是故事、终局。
   who 只能填这四个词之一，**不要填人名**。各 2–3 句，**只基于上面两段文字**，
   说这条判断在这个视角下最大的问题。若该视角缺少材料无法评价（尤其价格 / 估值），
   就直说「缺 X，看不了」，不要编数字。
"#,
    );
    s
}

// ─── 解析

/// 过一遍方向性拦截并压成一行
///
/// 提示词已禁止，但模型偶尔会"好心"补一句建议。那一句一旦被用户看到，整个功能
/// 就从"审查工具"变成"荐股工具"，所以解析后必须再查一遍。
fn sanitize(text: &str, max: usize) -> String {
    if looks_directional(text) {
        return "（模型给出了方向性表述，已省略）".to_string();
    }
    one_line(text, max)
}

/// 解析立论者输出
fn parse_argument(raw: &str) -> Result<Argument, String> {
    let value = crate::research::parse_json_loose(raw).ok_or("立论输出不是 JSON")?;
    let text = value
        .get("argument")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if text.is_empty() {
        return Err("立论没有给出论证正文".to_string());
    }

    let list = value
        .get("assumptions")
        .and_then(|v| v.as_array())
        .ok_or("立论输出缺少 assumptions 数组")?;

    let mut assumptions = Vec::new();
    for (i, item) in list.iter().take(MAX_ASSUMPTIONS).enumerate() {
        let body = item
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if body.is_empty() {
            continue;
        }
        // id 沿用模型给的（后两席靠它指代），缺了才按序号补——重编号会让质疑里的引用错位
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("A{}", i + 1));
        let if_wrong = item
            .get("ifWrong")
            .or_else(|| item.get("if_wrong"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        assumptions.push(KeyAssumption {
            id,
            text: sanitize(&body, 160),
            if_wrong: sanitize(&if_wrong, 160),
        });
    }

    if assumptions.len() < 2 {
        return Err("立论只给出不到两条关键假设，无法组织交叉质证".to_string());
    }

    Ok(Argument {
        text: sanitize(&text, 1400),
        assumptions,
    })
}

/// 把模型写的状态词归一
fn norm_state(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "stands" | "stand" | "hold" | "holds" | "ok" => "stands",
        "broken" | "break" | "brokend" | "fails" | "fail" | "refuted" => "broken",
        _ => "insufficient",
    }
}

/// 解析质疑者输出，并按素材白名单剔除编造的出处
fn parse_cross_exam(
    raw: &str,
    allowed: &HashSet<String>,
    assumptions: &[KeyAssumption],
) -> Result<CrossExam, String> {
    let value = crate::research::parse_json_loose(raw).ok_or("质疑输出不是 JSON")?;
    let list = value
        .get("attacks")
        .and_then(|v| v.as_array())
        .ok_or("质疑输出缺少 attacks 数组")?;

    let valid: HashSet<&str> = assumptions.iter().map(|a| a.id.as_str()).collect();

    let mut attacks = Vec::new();
    let mut untraced = 0i64;
    for item in list.iter().take(MAX_ATTACKS) {
        let target = item
            .get("assumption")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        // 攻击不指向任何一条已声明假设的，直接丢：留着它会让裁决者判一个不存在的对象
        if !valid.contains(target.as_str()) {
            continue;
        }
        let mut detail = item
            .get("detail")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if detail.is_empty() {
            continue;
        }

        let mut refs: Vec<String> = item
            .get("refs")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| r.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        refs.dedup();

        let before = refs.len();
        refs.retain(|r| allowed.contains(r));
        let traced = refs.len() == before;
        if !traced {
            untraced += 1;
            detail.push_str("〔部分出处未核对〕");
        }

        attacks.push(Attack {
            assumption: target,
            verdict: norm_state(item.get("verdict").and_then(|v| v.as_str()).unwrap_or(""))
                .to_string(),
            detail: sanitize(&detail, 300),
            refs,
            check: sanitize(
                item.get("check").and_then(|v| v.as_str()).unwrap_or(""),
                120,
            ),
            traced,
        });
    }

    if attacks.is_empty() {
        return Err("质疑没有针对任何一条已声明假设给出可用的攻击".to_string());
    }

    let mut uncovered = Vec::new();
    if let Some(list) = value.get("uncovered").and_then(|v| v.as_array()) {
        for item in list.iter().take(4) {
            let why = item
                .get("why")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if why.is_empty() {
                continue;
            }
            let mut refs: Vec<String> = item
                .get("refs")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| r.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            refs.retain(|r| allowed.contains(r));
            uncovered.push(Uncovered {
                refs,
                why: sanitize(&why, 200),
            });
        }
    }

    Ok(CrossExam {
        attacks,
        uncovered,
        untraced,
    })
}

/// 解析裁决者输出
///
/// 三条修正都在这里做，因为它们都属于"模型可能自相矛盾"的地方：
/// 1. 漏判的假设补成 `insufficient`（当 stands 会把没审的部分算成通过）
/// 2. `legsLeft` 不采信模型自报的数，按实际 state 重算
/// 3. 四个视角只保留固定名单，顺序固定，缺的补"未评价"
fn parse_judgement(raw: &str, assumptions: &[KeyAssumption]) -> Result<Judgement, String> {
    let value = crate::research::parse_json_loose(raw).ok_or("裁决输出不是 JSON")?;

    let mut given: HashMap<String, (String, String)> = HashMap::new();
    if let Some(list) = value.get("assumptions").and_then(|v| v.as_array()) {
        for item in list.iter() {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if id.is_empty() {
                continue;
            }
            let state = norm_state(item.get("state").and_then(|v| v.as_str()).unwrap_or(""))
                .to_string();
            let why = sanitize(
                item.get("why").and_then(|v| v.as_str()).unwrap_or(""),
                200,
            );
            given.insert(id, (state, why));
        }
    }

    let mut verdicts = Vec::new();
    let mut legs_left = 0i64;
    for a in assumptions {
        let (state, why) = given.remove(&a.id).unwrap_or_else(|| {
            (
                "insufficient".to_string(),
                "裁决没有覆盖这条假设".to_string(),
            )
        });
        if state == "stands" {
            legs_left += 1;
        }
        verdicts.push(AssumptionVerdict {
            id: a.id.clone(),
            state,
            why,
        });
    }

    let missing = value
        .get("missingFalsifier")
        .or_else(|| value.get("missing_falsifier"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    // 四个视角：只认固定名单，防模型自己加位；缺失的补一条诚实的空位
    let mut by_who: HashMap<String, String> = HashMap::new();
    if let Some(list) = value.get("masters").and_then(|v| v.as_array()) {
        for item in list.iter() {
            let who = item
                .get("who")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let view = item
                .get("view")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if LENSES.contains(&who.as_str()) && !view.is_empty() {
                by_who.insert(who, sanitize(&view, 260));
            }
        }
    }
    let masters = LENSES
        .iter()
        .map(|who| MasterView {
            who: (*who).to_string(),
            view: by_who
                .remove(*who)
                .unwrap_or_else(|| "（这次没有给出评价）".to_string()),
        })
        .collect();

    Ok(Judgement {
        assumptions: verdicts,
        legs_left,
        legs_total: assumptions.len() as i64,
        missing_falsifier: sanitize(&missing, 200),
        masters,
    })
}

// ─── 执行

/// 一句话裁决（落库用于列表展示）
fn verdict_line(j: &Judgement) -> String {
    if j.legs_total == 0 {
        return "没有关键假设".to_string();
    }
    format!("{} 条假设剩 {} 条站着", j.legs_total, j.legs_left)
}

/// 跑一次三席审查
///
/// `challenger` 是质疑席用的第二模型；`None` 表示未配置，回退到 `provider`。
/// 回退是允许的（不是每个用户都有第二个 API key），但结果里的 `same_model`
/// 必须如实置位，界面据此提示「质疑者与立论者是同一个模型」。
///
/// # 为什么只换质疑席
/// 质疑席的职责就是不同意。同一个模型的偏好一致：立论者认定的关键假设，
/// 换同一个模型去打断，天然更容易顺着它的框架走——这是结构性缺陷，不是调参能解决的。
/// 裁决席不换：它看不到素材、输入最小，换模型收益小而成本翻倍，
/// 且 `T_JUDGE` 的可复现性要在新模型上重新验证。
///
/// # 为什么配了第二模型就不许静默回退
/// 第二模型配置存在但请求失败（401 / 超时）时直接报错，不回退主模型。
/// 静默回退等于"配了但没生效"，而用户不会知道——比明确失败更糟。
pub async fn run(
    pool: &SqlitePool,
    provider: &AIProvider,
    challenger_provider: Option<&AIProvider>,
    thesis_id: i64,
) -> Result<DebateReport, String> {
    let m = material(pool, thesis_id).await?;

    // 空素材直接拒。比「找反证」更严：那边缺材料还能凭判断本身说点什么，
    // 这边三席要交叉质证，一条证据一条事件都没有时辩的是空气
    if m.support.is_empty() && m.oppose.is_empty() && m.mixed.is_empty() && m.events.is_empty() {
        return Err(
            "这条判断还没有任何证据或近期事件，三席没有可辩的材料：先挂几条证据再来".to_string(),
        );
    }

    let allowed = allowed_refs(&m);
    // 质疑席用哪个模型：配了就用配的，没配就用主模型
    let challenger_p = challenger_provider.unwrap_or(provider);

    // 第一席：立论
    let raw_proponent =
        chat_completion(provider, &build_proponent_prompt(&m), Some(T_PROPONENT), "三席审查·立论")
            .await?;
    let proponent = parse_argument(&raw_proponent)?;

    // 第二席：质疑（看得见立论全文，看不见裁决）
    //
    // ⚠️ 这一席的失败不允许回退主模型重试：用户配了第二模型却悄悄用回主模型，
    //    得到的是一份"看起来跨模型、实际同模型"的结果，比直接报错更难发现。
    let raw_challenger = chat_completion(
        challenger_p,
        &build_cross_prompt(&m, &proponent),
        Some(T_CHALLENGER),
        "三席审查·质疑",
    )
    .await?;
    let challenger = parse_cross_exam(&raw_challenger, &allowed, &proponent.assumptions)?;

    // 第三席：裁决（只有前两席的对话，没有素材）
    let raw_judge = chat_completion(
        provider,
        &build_judge_prompt(&proponent, &challenger),
        Some(T_JUDGE),
        "三席审查·裁决",
    )
    .await?;
    let judge = parse_judgement(&raw_judge, &proponent.assumptions)?;

    let report = DebateReport {
        thesis_id,
        model: provider.model.clone(),
        challenger_model: challenger_p.model.clone(),
        same_model: challenger_provider.is_none(),
        proponent,
        challenger,
        judge,
        raw_proponent,
        raw_challenger,
        raw_judge,
    };

    save(pool, &report).await?;
    Ok(report)
}

/// 落库
///
/// 存整份 payload 而不拆列：三轮原文是给人看、也给下一次模型看的，
/// 拆列后既要维护 schema 又要写反序列化，收益为零。可查询的只有对比字段。
///
/// `challenger_model` 单独存一列而不是只靠 payload：它要参与
/// 「换模型之后剩几条腿」的对比，而 payload 里的 JSON 没法在 SQL 里比。
pub async fn save(pool: &SqlitePool, report: &DebateReport) -> Result<i64, String> {
    let payload = serde_json::to_string(report).map_err(|e| format!("序列化审查结果失败：{e}"))?;
    let res = sqlx::query(
        "INSERT INTO thesis_debates
           (thesis_id, model, challenger_model, legs_left, legs_total, verdict, payload)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(report.thesis_id)
    .bind(&report.model)
    .bind(&report.challenger_model)
    .bind(report.judge.legs_left)
    .bind(report.judge.legs_total)
    .bind(verdict_line(&report.judge))
    .bind(payload)
    .execute(pool)
    .await
    .map_err(|e| format!("保存审查记录失败：{e}"))?;
    Ok(res.last_insert_rowid())
}

/// 读历史审查
///
/// 只取对比需要的字段：这个列表的用途是"上次剩几条腿、这次剩几条"，
/// 把三轮原文一起拉回来会让打开论点详情变慢，而用户绝大多数时候不看正文。
pub async fn history(
    pool: &SqlitePool,
    thesis_id: i64,
    limit: u32,
) -> Result<Vec<DebateHistoryItem>, String> {
    let limit = limit.clamp(1, 50) as i64;
    // COALESCE 兜住旧库：加列之前存的历史行没有 challenger_model，
    // 直接 get 会 panic 而不是返回空串——历史记录读不出来比少一个字段严重得多。
    let rows = sqlx::query(
        "SELECT id, model, COALESCE(challenger_model, '') AS challenger_model,
                legs_left, legs_total, verdict, created_at
         FROM thesis_debates WHERE thesis_id = ?
         ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(thesis_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取审查记录失败：{e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| DebateHistoryItem {
            id: r.get("id"),
            model: r.get("model"),
            challenger_model: r.get("challenger_model"),
            legs_left: r.get("legs_left"),
            legs_total: r.get("legs_total"),
            verdict: r.get("verdict"),
            created_at: r.get("created_at"),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_assumptions() -> Vec<KeyAssumption> {
        vec![
            KeyAssumption {
                id: "A1".into(),
                text: "Q4 储能出货同比 +40%".into(),
                if_wrong: "增长逻辑不成立".into(),
            },
            KeyAssumption {
                id: "A2".into(),
                text: "毛利率维持 30% 以上".into(),
                if_wrong: "利润端撑不住".into(),
            },
        ]
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.expect("建库失败");
        crate::db::create_tables(&pool).await.expect("建表失败");
        sqlx::query("INSERT INTO entities (id, name) VALUES (1, '宁德时代')")
            .execute(&pool)
            .await
            .expect("插入实体失败");
        sqlx::query("INSERT INTO feeds (id, name, url) VALUES (1, '源', 'https://e.com/f.xml')")
            .execute(&pool)
            .await
            .expect("插入源失败");
        sqlx::query(
            "INSERT INTO articles (id, feed_id, guid, link, title, summary, published_at)
             VALUES (1, 1, 'g1', 'https://e.com/1', '宁德时代 Q3 财报', '营收同比增长 12%', datetime('now'))",
        )
        .execute(&pool)
        .await
        .expect("插入文章失败");
        sqlx::query(
            "INSERT INTO theses (id, statement, entity_id, status, confidence)
             VALUES (1, '储能装机量将继续超预期', 1, 'active', 4)",
        )
        .execute(&pool)
        .await
        .expect("插入论点失败");
        pool
    }

    #[test]
    fn parse_argument_keeps_model_ids() {
        // id 必须沿用模型给的：第二席的 attacks 引用的就是这些 id，重编号会错位
        let raw = r#"{"argument":"储能出货高增","assumptions":[
            {"id":"K1","text":"Q4 出货同比 +40%","ifWrong":"增长逻辑不成立"},
            {"id":"K2","text":"毛利率维持 30%","ifWrong":"利润撑不住"}]}"#;
        let a = parse_argument(raw).expect("应能解析");
        assert_eq!(a.assumptions[0].id, "K1");
        assert_eq!(a.assumptions[1].id, "K2");
        assert_eq!(a.assumptions.len(), 2);
    }

    #[test]
    fn parse_argument_rejects_single_assumption() {
        let raw = r#"{"argument":"只有一句话","assumptions":[{"id":"A1","text":"x","ifWrong":"y"}]}"#;
        assert!(parse_argument(raw).is_err(), "少于一上条假设无法组织质证");
    }

    #[test]
    fn cross_exam_drops_attacks_on_unknown_assumptions() {
        // 指向不存在假设的攻击必须丢：留着会让裁决者判一个不存在的对象
        let mut allowed = HashSet::new();
        allowed.insert("证据#1".to_string());
        let raw = r#"{"attacks":[
            {"assumption":"A9","verdict":"broken","detail":"编的假设","refs":[],"check":""},
            {"assumption":"A1","verdict":"broken","detail":"出货数据只覆盖前三季度","refs":["证据#1"],"check":"查 Q4 月度数据"}]}"#;
        let c = parse_cross_exam(raw, &allowed, &sample_assumptions()).expect("应能解析");
        assert_eq!(c.attacks.len(), 1);
        assert_eq!(c.attacks[0].assumption, "A1");
        assert!(c.attacks[0].traced);
        assert_eq!(c.untraced, 0);
    }

    #[test]
    fn cross_exam_flags_fabricated_refs() {
        let mut allowed = HashSet::new();
        allowed.insert("证据#1".to_string());
        let raw = r#"{"attacks":[
            {"assumption":"A1","verdict":"insufficient","detail":"缺 Q4 出货数据","refs":["证据#99"],"check":"查月报"}]}"#;
        let c = parse_cross_exam(raw, &allowed, &sample_assumptions()).expect("应能解析");
        assert!(c.attacks[0].refs.is_empty(), "编造的出处必须剔除");
        assert!(!c.attacks[0].traced);
        assert_eq!(c.untraced, 1);
        assert!(c.attacks[0].detail.contains("待查") || c.attacks[0].detail.contains("未核对"));
    }

    #[test]
    fn judgement_fills_missing_assumptions_as_insufficient() {
        // 漏判当 stands 会把没审的部分算成通过，必须补 insufficient
        let raw = r#"{"assumptions":[{"id":"A1","state":"stands","why":"证据一致"}],
                      "legsLeft":9,"legsTotal":9,"missingFalsifier":"Q4 出货同比转负","masters":[]}"#;
        let j = parse_judgement(raw, &sample_assumptions()).expect("应能解析");
        assert_eq!(j.assumptions.len(), 2);
        assert_eq!(j.assumptions[0].state, "stands");
        assert_eq!(j.assumptions[1].state, "insufficient");
        // 自报的 legsLeft 不采信，按实际 state 重算
        assert_eq!(j.legs_left, 1);
        assert_eq!(j.legs_total, 2);
    }

    #[test]
    fn judgement_keeps_lenses_in_fixed_order_and_rejects_outsiders() {
        let raw = r#"{"assumptions":[{"id":"A1","state":"broken","why":"x"},{"id":"A2","state":"stands","why":"y"}],
                      "legsLeft":1,"legsTotal":2,"missingFalsifier":"z",
                      "masters":[{"who":"生意还是故事","view":"这是故事不是生意"},
                                 {"who":"巴菲特","view":"必涨"}]}"#;
        let j = parse_judgement(raw, &sample_assumptions()).expect("应能解析");
        assert_eq!(j.masters.len(), 4, "固定四个视角，缺的补空位");
        assert_eq!(j.masters[0].who, "管理层");
        assert_eq!(j.masters[2].who, "生意还是故事");
        assert_eq!(j.masters[2].view, "这是故事不是生意");
        // 人名不再是被承认的署名：模型若还按旧提示词输出，必须被剔除
        assert!(j.masters.iter().all(|m| m.who != "巴菲特"), "人名必须剔除");
        assert_eq!(j.masters[1].view, "（这次没有给出评价）", "缺的补空位");
    }

    #[test]
    fn directional_text_is_replaced() {
        // 兜底层：提示词禁了，模型仍可能补一句建议
        let out = sanitize("因此建议买入并持有三年", 100);
        assert!(!out.contains("买入"));
        assert!(out.contains("已省略"));
    }

    #[tokio::test]
    async fn empty_material_is_rejected() {
        let pool = pool().await;
        // 指向一个必然连不上的地址：这个用例要证明的是"在调用模型之前就拒"，
        // 所以真发出去请求反而说明前置校验漏了
        let provider = AIProvider {
            api_url: "http://127.0.0.1:1".into(),
            api_key: "k".into(),
            model: "m".into(),
            ..Default::default()
        };
        // 没有证据、没有事件：必须在调用模型之前就拒，否则是白花钱
        let err = run(&pool, &provider, None, 1)
            .await
            .expect_err("空素材必须报错");
        assert!(err.contains("没有可辩的材料"), "实际：{err}");
    }

    #[tokio::test]
    async fn history_returns_empty_for_new_thesis() {
        let pool = pool().await;
        let items = history(&pool, 1, 10).await.expect("读取应成功");
        assert!(items.is_empty());
    }

    #[tokio::test]
    async fn save_then_history_roundtrip() {
        let pool = pool().await;
        let report = DebateReport {
            thesis_id: 1,
            model: "m".into(),
            challenger_model: "c".into(),
            same_model: false,
            proponent: Argument {
                text: "储能出货高增".into(),
                assumptions: sample_assumptions(),
            },
            challenger: CrossExam {
                attacks: vec![],
                uncovered: vec![],
                untraced: 0,
            },
            judge: Judgement {
                assumptions: vec![AssumptionVerdict {
                    id: "A1".into(),
                    state: "stands".into(),
                    why: "证据一致".into(),
                }],
                legs_left: 1,
                legs_total: 2,
                missing_falsifier: "Q4 出货同比转负".into(),
                masters: vec![],
            },
            raw_proponent: String::new(),
            raw_challenger: String::new(),
            raw_judge: String::new(),
        };
        save(&pool, &report).await.expect("保存应成功");
        let items = history(&pool, 1, 10).await.expect("读取应成功");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].legs_left, 1);
        assert_eq!(items[0].legs_total, 2);
        assert!(items[0].verdict.contains("剩 1 条"));
        // 质疑席模型要能读回来：它是"换模型后剩几条腿"对比的唯一依据
        assert_eq!(items[0].challenger_model, "c");
    }

    /// 旧库的历史行没有 `challenger_model` 列的值，读出来必须是空串而不是 panic
    ///
    /// 这条不是形式主义：`sqlx` 的 `Row::get` 遇到 NULL 会 panic，
    /// 一旦炸在历史列表上，用户看到的是"打开论点详情就白屏"，而不是少一个字段。
    #[tokio::test]
    async fn legacy_row_without_challenger_model_reads_as_empty() {
        let pool = pool().await;
        // 显式只写旧列，模拟加列之前存下的历史记录
        sqlx::query(
            "INSERT INTO thesis_debates
               (thesis_id, model, legs_left, legs_total, verdict, payload)
             VALUES (1, 'm', 2, 3, '3 条假设剩 2 条站着', '{}')",
        )
        .execute(&pool)
        .await
        .expect("插入旧行应成功");
        let items = history(&pool, 1, 10).await.expect("读取应成功");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].challenger_model, "", "旧行应读成空串");
    }
}
