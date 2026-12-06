//! 归纳层数字校验：产出里的每个数字，必须能在本次素材里找到出处
//!
//! # 为什么需要这一层
//! 抽取层（[`super::extract`]）已经要求 evidence 原样回填原文片段，Agent 问答有
//! `ensure_citations` 兜底，但**归纳环节是空的**：周期报告、速览图、事件报告都是
//! 模型自由生成，正文写「某公司 Q3 营收增长 40%」时，没有任何机制能回查这个 40%。
//!
//! 这些恰恰是要发出去给别人看的产出。一个数字对不上，用户质疑的不是那个数字，
//! 是整个产品。
//!
//! # 判定在代码里，不在提示词里
//! 提示词只能"要求"带来源，判定必须由代码做——`a3-no-citation` 那次抖动已经证明
//! 提示词堆叠不可靠。本模块只做一件事：把产出文本里的数字与素材文本里的数字做
//! 集合比对，对不上的插入 [`UNVERIFIED_MARK`] 标记。
//!
//! # 边界（写清楚，免得被当成能力更强）
//! - 只校验「在这些素材里**出现过**」，不校验「用得**对不对**」。素材说 40% 增长，
//!   模型写成下降 40%，这里查不出来——那是人的判断，报告里如实交代这个边界。
//! - 不校验日期、年份、编号、序号、指数名、均线天数（见 [`is_excluded`]）
//! - 不做单位换算之外的推理：`1.2 亿` 与 `12000 万` 视为同一个数，`40%` 与 `40 亿`
//!   视为两个数
//!
//! # 误标比漏标更伤信任
//! 拿不准时归入「未核实」并在报告头交代，不静默放过；但也不为了"看起来严格"而
//! 把明显是日期、编号的东西标出来——那样的报告没人愿意转发。

use std::collections::HashSet;

/// 未核实标记：插在数字后面，正文与导出件共用同一份文本
pub const UNVERIFIED_MARK: &str = "〔未核实〕";

/// 单次校验最多插入的标记数
///
/// 上限的作用是防止一份彻底跑偏的报告被插成满屏标记——那样反而不如一句
/// "本文数字无法核实"。超出时仍然计数，只是不再逐处插标记。
const MAX_MARKS: usize = 40;

/// 数字的量纲类别
///
/// 比对时**类别必须相容**：`40%` 不能由 `40 亿` 顶替。空类别是"没写单位"，
/// 与任何类别相容（素材里裸写的 40 也能支撑正文的 40%）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum UnitClass {
    /// 百分比 / 百分点 / bp
    Percent,
    /// 金额（元、万元、亿元、美元…）
    Money,
    /// 计数与计量（家、台、吨、倍、GWh…）
    Count,
    /// 没写单位
    Empty,
}

impl UnitClass {
    /// 两个类别是否相容（空类别与任何类别相容）
    fn compatible(self, other: Self) -> bool {
        self == other || self == UnitClass::Empty || other == UnitClass::Empty
    }
}

/// 从文本里抽出的一个数字
#[derive(Debug, Clone)]
struct NumberToken {
    /// 归一后的数值（`1.2 亿` → 1.2e8），比对只看这个
    base: f64,
    /// 量纲类别
    class: UnitClass,
    /// 原文片段（含单位），用于报告头的"哪几处没核实"
    raw: String,
    /// 在原文中的字节终点（含单位）；插入标记时用
    end: usize,
}

/// 校验结果
#[derive(Debug, Clone)]
pub struct VerifyOutcome {
    /// 插好标记的文本（无未核实时与输入完全一致）
    pub text: String,
    /// 未核实的处数（可能大于实际插入的标记数，见 [`MAX_MARKS`]）
    pub unverified: usize,
    /// 未核实数字的去重清单（报告头展示用，最多 10 个）
    pub samples: Vec<String>,
}

impl VerifyOutcome {
    /// 供 `report_periods.verify_note` 落库的一句话说明
    ///
    /// 干净时返回空串（列表里不必显示"0 处未核实"，那是噪音）。
    pub fn note(&self) -> String {
        if self.unverified == 0 {
            return String::new();
        }
        let listed = self.samples.join("、");
        if listed.is_empty() {
            format!("{} 处数字在素材中找不到出处", self.unverified)
        } else {
            format!(
                "{} 处数字在素材中找不到出处：{}",
                self.unverified, listed
            )
        }
    }
}

/// 校验一段产出文本，并给未核实的数字插标记
///
/// # 参数
/// * `text` - 待校验的正文（markdown 或纯文本均可）
/// * `corpus` - 本次素材的全文；调用方负责把标题、摘要、正文、结构化字段
///   （金额 / 比例 / 日期）都拼进来，**不要只拼原文片段**
///
/// # 返回值
/// 插好标记的文本 + 未核实计数 + 去重样本
pub fn verify(text: &str, corpus: &str) -> VerifyOutcome {
    let expected = extract(corpus);
    // 素材侧的集合：(归一数值, 类别)。用格式化后的字符串做键，避开浮点相等
    let mut pool: HashSet<(String, UnitClass)> = HashSet::new();
    let mut bare: HashSet<String> = HashSet::new();
    for t in &expected {
        let key = num_key(t.base);
        pool.insert((key.clone(), t.class));
        if t.class == UnitClass::Empty {
            bare.insert(key);
        }
    }

    let tokens = extract(text);
    let mut hits: Vec<&NumberToken> = Vec::new();
    for t in &tokens {
        let key = num_key(t.base);
        let matched = pool.contains(&(key.clone(), t.class))
            || bare.contains(&key)
            || matches_any_class(&pool, &key, t.class);
        if !matched {
            hits.push(t);
        }
    }

    if hits.is_empty() {
        return VerifyOutcome {
            text: text.to_string(),
            unverified: 0,
            samples: Vec::new(),
        };
    }

    // 从后往前插，前面的偏移才不会被已插入的标记顶偏
    let mut out = text.to_string();
    for t in hits.iter().rev().take(MAX_MARKS) {
        out.insert_str(t.end, UNVERIFIED_MARK);
    }

    let mut samples: Vec<String> = Vec::new();
    for t in &hits {
        if samples.len() >= 10 {
            break;
        }
        if !samples.contains(&t.raw) {
            samples.push(t.raw.clone());
        }
    }

    VerifyOutcome {
        text: out,
        unverified: hits.len(),
        samples,
    }
}

/// 素材侧是否有一个同值、类别相容的数字
fn matches_any_class(
    pool: &HashSet<(String, UnitClass)>,
    key: &str,
    class: UnitClass,
) -> bool {
    pool.iter()
        .any(|(k, c)| k == key && c.compatible(class))
}

/// 归一数值的键：保留 6 位有效数字，避免 `1.2e8` 与 `120000000.0000001` 判不相等
fn num_key(v: f64) -> String {
    format!("{:.6e}", v)
}

/// 从文本里抽出全部数字
fn extract(text: &str) -> Vec<NumberToken> {
    let bytes = text.as_bytes();
    let skips = skip_ranges(text);
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            // 按整字符前进：逐字节 +1 会停在 UTF-8 中间，后面切切片直接 panic
            i += char_len(bytes[i]);
            continue;
        }
        // URL / 链接目标里的数字（/2026/12/06/、id=123）不是正文数据
        if skips.iter().any(|(s, e)| i >= *s && i < *e) {
            i += char_len(bytes[i]);
            continue;
        }

        let start = i;
        let mut int_part = String::new();
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                int_part.push(bytes[i] as char);
                i += 1;
            } else if bytes[i] == b',' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                // 千分位：1,200 → 1200
                i += 1;
            } else {
                break;
            }
        }

        let mut frac = String::new();
        if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                frac.push(bytes[i] as char);
                i += 1;
            }
        }

        let value: f64 = if frac.is_empty() {
            int_part.parse().unwrap_or(f64::NAN)
        } else {
            format!("{}.{}", int_part, frac).parse().unwrap_or(f64::NAN)
        };

        let (unit_len, mult, class) = read_unit(&text[i..]);
        let end = i + unit_len;

        if value.is_nan() || is_excluded(text, start, end, value, &int_part, class) {
            i = end.max(start + 1);
            continue;
        }

        out.push(NumberToken {
            base: value * mult,
            class,
            raw: text[start..end].to_string(),
            end,
        });
        i = end.max(i);
    }

    out
}

/// 单位表：按长度降序匹配，长的先试（否则 `亿元` 会被 `亿` 截断）
///
/// 返回 `(字节长度, 量级倍数, 类别)`。倍数把 `亿 / 万 / 千` 折算进数值，
/// 这样 `1.2 亿` 与 `12000 万` 会归一到同一个数。
const UNITS: &[(&str, f64, UnitClass)] = &[
    ("个百分点", 1.0, UnitClass::Percent),
    ("亿美元", 1e8, UnitClass::Money),
    ("亿元", 1e8, UnitClass::Money),
    ("万元", 1e4, UnitClass::Money),
    ("港元", 1.0, UnitClass::Money),
    ("美元", 1.0, UnitClass::Money),
    ("日元", 1.0, UnitClass::Money),
    ("欧元", 1.0, UnitClass::Money),
    ("人民币", 1.0, UnitClass::Money),
    ("GWh", 1.0, UnitClass::Count),
    ("MWh", 1.0, UnitClass::Count),
    ("kWh", 1.0, UnitClass::Count),
    ("MW", 1.0, UnitClass::Count),
    ("GW", 1.0, UnitClass::Count),
    ("kW", 1.0, UnitClass::Count),
    ("pct", 1.0, UnitClass::Percent),
    ("BP", 1.0, UnitClass::Percent),
    ("bp", 1.0, UnitClass::Percent),
    ("％", 1.0, UnitClass::Percent),
    ("%", 1.0, UnitClass::Percent),
    ("亿", 1e8, UnitClass::Money),
    ("万", 1e4, UnitClass::Money),
    ("千", 1e3, UnitClass::Count),
    ("元", 1.0, UnitClass::Money),
    ("块", 1.0, UnitClass::Money),
    ("倍", 1.0, UnitClass::Count),
    ("吨", 1.0, UnitClass::Count),
    ("台", 1.0, UnitClass::Count),
    ("辆", 1.0, UnitClass::Count),
    ("艘", 1.0, UnitClass::Count),
    ("架", 1.0, UnitClass::Count),
    ("家", 1.0, UnitClass::Count),
    ("人", 1.0, UnitClass::Count),
    ("片", 1.0, UnitClass::Count),
    ("只", 1.0, UnitClass::Count),
    ("笔", 1.0, UnitClass::Count),
    ("条", 1.0, UnitClass::Count),
    ("项", 1.0, UnitClass::Count),
    ("次", 1.0, UnitClass::Count),
    ("个", 1.0, UnitClass::Count),
];

/// UTF-8 首字节对应的字符字节数
fn char_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b < 0xE0 {
        2
    } else if b < 0xF0 {
        3
    } else {
        4
    }
}

/// 读数字后面的单位
///
/// 中文写作习惯在数字与单位之间留空格（`40 亿元`），因此先跳过至多两个空格再匹配；
/// 跳过的长度计入返回的字节长度，插入标记时才会落在单位之后。
///
/// 返回 `(字节长度, 量级倍数, 类别)`；没匹配到单位时返回 `(0, 1.0, Empty)`。
fn read_unit(rest: &str) -> (usize, f64, UnitClass) {
    let skipped = rest
        .char_indices()
        .take_while(|(_, c)| *c == ' ')
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    // 只容忍一个空格：`40  亿` 这种异常写法按"无单位"处理，避免把两个不相干的词连起来
    let skipped = if skipped <= 1 { skipped } else { 0 };
    let tail = &rest[skipped..];

    for (unit, mult, class) in UNITS {
        if tail.starts_with(unit) {
            return (skipped + unit.len(), *mult, *class);
        }
    }
    (0, 1.0, UnitClass::Empty)
}

/// 判断一个数字是否属于"不该校验"的类别
///
/// 排除项与 `agent` 评测里的既有规则对齐：日期、年份、编号、序号、指数名、均线天数。
/// 这些不是"数据"，把它们标成未核实只会让报告看起来坏掉。
fn is_excluded(
    text: &str,
    start: usize,
    end: usize,
    value: f64,
    int_part: &str,
    class: UnitClass,
) -> bool {
    let prev = text[..start].chars().next_back();
    let next = text[end..].chars().next();

    // 1) 引用编号 / 列表序号：`[3]`、`#12`、`1.`、`2、`
    if matches!(prev, Some('[') | Some('#') | Some('（') | Some('(')) {
        return true;
    }
    if matches!(next, Some(']') | Some('）') | Some(')') | Some('、')) {
        return true;
    }
    // 行首的 "1." / "1）" 是有序列表标记
    if next == Some('.') && at_line_start(text, start) {
        return true;
    }
    // "第3季度""第 2 批"：序数
    if prev == Some('第') {
        return true;
    }

    // 2) 英文/型号前缀：Q3、H1、MA20、GPT4、iPhone15
    if let Some(p) = prev {
        if p.is_ascii_alphabetic() {
            return true;
        }
    }

    // 3) 日期与时间：2026-12-06、2026/12/06、12月、6日、09:30
    if matches!(next, Some('-') | Some('/') | Some(':') | Some('月') | Some('日') | Some('号') | Some('时') | Some('分') | Some('秒')) {
        return true;
    }
    if prev == Some(':') || prev == Some('-') || prev == Some('/') {
        // 2026-12 里的 12 前面是 '-'；但 "-5%" 这种负数也会命中。
        // 只有当紧邻的前一段是"数字 + 分隔符"时才判为日期片段。
        if looks_like_date_part(text, start) {
            return true;
        }
    }

    // 4) 年份：4 位数落在 1900–2100 且没写单位（"2026 年"另由 next 判定）
    if class == UnitClass::Empty
        && int_part.len() == 4
        && (1900.0..=2100.0).contains(&value)
    {
        return true;
    }

    // 5) 均线 / K 线周期：5日线、20日均线、60分钟线
    for suffix in ["日线", "日均线", "均线", "周线", "月线", "季线", "分钟线"] {
        if text[end..].starts_with(suffix) {
            return true;
        }
    }

    // 6) 指数名里的数字：沪深300、上证50、中证500、标普500、恒生指数 20000 点
    //    只认紧跟其后的情形，避免把"上证 50 家上市公司"里的 50 也放过——那种写法
    //    带单位"家"，本来就能被素材匹配到。
    let before = &text[..start];
    for name in [
        "沪深", "上证", "深证", "中证", "标普", "纳斯达克", "道琼斯", "恒生", "创业板", "科创",
    ] {
        if before.ends_with(name) {
            return true;
        }
    }

    false
}

/// 该位置是否是行首（前面只有空白）
fn at_line_start(text: &str, pos: usize) -> bool {
    text[..pos]
        .rsplit('\n')
        .next()
        .map(|line| line.trim().is_empty())
        .unwrap_or(true)
}

/// `pos` 前面的数字片段是否构成日期的一部分（如 `2026-12` 里的 `12`）
fn looks_like_date_part(text: &str, pos: usize) -> bool {
    let before = text[..pos].trim_end_matches(['-', '/', ':']);
    let digits = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .count();
    // 日期片段的左侧一定是 2 位（月/日/时）或 4 位（年）
    digits == 4 || digits == 2
}

/// 找出不需要扫描的区间：URL 与行内代码
///
/// URL 里的 `/2026/12/06/` 会被当成三个数字，行内代码里的示例数字同理。
/// 这两类都不是"正文数据"，先整段跳过比事后排除便宜。
fn skip_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let bytes = text.as_bytes();

    let mut i = 0;
    while i < bytes.len() {
        // URL：从 http:// 或 https:// 起到空白 / 右括号 / 右引号止
        if text[i..].starts_with("http://") || text[i..].starts_with("https://") {
            let end = text[i..]
                .find(|c: char| c.is_whitespace() || c == ')' || c == ']' || c == '"' || c == '\'')
                .map(|off| i + off)
                .unwrap_or(bytes.len());
            ranges.push((i, end));
            i = end;
            continue;
        }
        // 行内代码：`code`
        if bytes[i] == b'`' {
            if let Some(off) = text[i + 1..].find('`') {
                let end = i + 1 + off;
                ranges.push((i, end + 1));
                i = end + 1;
                continue;
            }
        }
        i += char_len(bytes[i]);
    }

    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 素材里有的数字不该被标
    #[test]
    fn keeps_numbers_present_in_corpus() {
        let corpus = "台积电三季度营收同比增长 40%，达到 235 亿美元。";
        let text = "台积电 Q3 营收增长 40%，规模 235 亿美元。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0, "全部有出处时不应标任何数字：{}", out.text);
        assert_eq!(out.text, text);
    }

    /// 素材里没有的数字必须被标出来
    #[test]
    fn marks_numbers_missing_from_corpus() {
        let corpus = "公司公告称营收同比增长 12%。";
        let text = "公司营收增长 87%，毛利率 45%。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 2, "两个数字都不在素材里");
        assert!(out.text.contains("87%〔未核实〕"));
        assert!(out.text.contains("45%〔未核实〕"));
    }

    /// 量纲不能互相冒充：40% 不能由 40 亿顶替
    #[test]
    fn does_not_match_across_unit_classes() {
        let corpus = "募资 40 亿元。";
        let text = "营收增长 40%。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 1, "40% 与 40 亿不是同一个数");
    }

    /// 量级归一：1.2 亿 与 12000 万 是同一个数
    #[test]
    fn normalizes_magnitude() {
        let corpus = "投资额 1.2 亿元。";
        let text = "投资额 12000 万元。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0);
    }

    /// 日期、年份、编号、指数名不该被标
    #[test]
    fn skips_dates_ordinals_and_index_names() {
        let corpus = "2026 年 12 月 6 日发布的沪深300 指数报 4521 点。";
        let text = "1. 2026 年 12 月 6 日，沪深300 收于 4521 点。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0, "不该标日期与指数名：{}", out.text);
    }

    /// URL 与行内代码里的数字不参与校验
    #[test]
    fn skips_urls_and_code() {
        let corpus = "无数据。";
        let text = "见 https://example.com/2026/12/06/report 与 `2024` 示例。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0);
    }

    /// 计数类单位也要能对上
    #[test]
    fn matches_count_units() {
        let corpus = "本期新增 3 家供应商，交付 1200 台设备。";
        let text = "新增 3 家供应商，交付 1200 台。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0);
    }

    /// 千分位写法要与裸数字等价
    #[test]
    fn handles_thousand_separators() {
        let corpus = "营收 1,250 万元。";
        let text = "营收 1250 万元。";
        let out = verify(text, corpus);
        assert_eq!(out.unverified, 0);
    }
}
