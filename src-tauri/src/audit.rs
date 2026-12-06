//! 台账防篡改登记簿（本地哈希链）
//!
//! # 为什么需要
//! 论点台账的全部价值在于「当时是怎么想的」。数据库里已经有变更留痕，但留痕记录
//! 本身能被直接改库绕过——打开 `readflow.db` 改一行，界面看不出来。这不是安全
//! 问题（本机数据，用户本来就有权限），是**证据价值**问题：一份能被无声改写的历史，
//! 不能用来证明"我当时判断错了"。
//!
//! 这里做的是一条只追加的哈希链：每条记录带前一条的哈希，任何一条被改，它之后的
//! 全部对不上。**它能发现绕开软件的改动，不能阻止改动**——界面文案必须这么说，
//! 不能写"已保护"。
//!
//! # 存在哪
//! `<数据目录>/audit/chain.jsonl`，与数据库同目录、独立文件。刻意不放进 SQLite：
//! 放在同一个库里，改库的人顺手就把链也改了；独立文件至少要多做一步。
//!
//! # 两条工程约束
//! 1. **链在业务事务 commit 之前追加**：追加失败就回滚业务，不会出现"改了但没记"。
//!    反向情况（链写了但 commit 失败）会留一条"库里不存在"的记录，核对时能识别，
//!    属于**可检测**状态，不是静默损坏。
//! 2. **摘要输入用规范化字段串，不直接哈希 JSON**：JSON 的键顺序与空白会随序列化
//!    实现漂移，那会造成"内容没变但校验失败"的假报警。
//!
//! # 不做什么
//! - 不登记每次阅读点击：链会膨胀到几万行，真正的变更被噪音淹没
//! - 不做远程存证：与"数据留本机"的定位冲突
//! - 不做密钥签名：没有可信第三方，签名只能证明"是本机签的"，不比哈希链多

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 链文件所在目录（启动阶段注入，cron 回调也能用）
static AUDIT_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 链的写锁 + 内存里的链头缓存
///
/// 缓存是为了避免每次追加都读一遍整个文件：链变长之后，读尾部的成本会线性上升。
static STATE: Mutex<Option<ChainHead>> = Mutex::new(None);

/// 链头：最后一条的序号与哈希
#[derive(Debug, Clone)]
struct ChainHead {
    seq: u64,
    hash: String,
}

/// 一条登记记录（JSONL 的一行）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// 从 1 开始递增
    pub seq: u64,
    /// 本地时间（RFC3339）
    pub ts: String,
    /// 事件类型：thesis / evidence / report / coverage
    pub kind: String,
    /// 主体标识（如 `thesis:12`、`period:34`）
    pub subject: String,
    /// 变更摘要（人可读，不含换行）
    pub detail: String,
    /// 前一条的哈希；第一条为空串
    pub prev: String,
    /// 本条哈希
    pub hash: String,
}

/// 核对结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    /// 记录条数
    pub entries: u64,
    /// 链头哈希（最后一条的 hash）；空链为空串
    pub head: String,
    /// 是否完整
    pub ok: bool,
    /// 第一处断点的序号（1 基）；`ok` 为真时为 0
    pub broken_at: u64,
    /// 断点原因（人话）
    pub reason: String,
    /// 链文件路径（界面要能告诉用户"文件在哪"）
    pub path: String,
}

/// 注入链目录（启动阶段调用一次）
///
/// 与 `research::report::set_reports_dir` 同一思路：cron 回调与后台任务拿不到
/// `AppHandle`，目录必须在启动时解析好。
pub fn init(dir: PathBuf) {
    let _ = AUDIT_DIR.set(dir);
}

/// 链文件路径；未初始化时返回 `None`（测试与早期启动阶段会走到）
fn chain_file() -> Option<PathBuf> {
    AUDIT_DIR.get().map(|d| d.join("chain.jsonl"))
}

/// 追加一条记录
///
/// # 参数
/// * `kind` - 事件类型（thesis / evidence / report / coverage）
/// * `subject` - 主体标识
/// * `detail` - 变更摘要；内部会剥掉换行（一行一条 JSONL 是格式约束）
///
/// # 返回值
/// 成功返回本条哈希；未初始化或写盘失败返回错误
///
/// # 错误
/// 调用方在**业务提交前**调用本函数，失败即回滚——"改了但没记"是不能接受的状态。
pub fn record(kind: &str, subject: &str, detail: &str) -> Result<String, String> {
    let Some(path) = chain_file() else {
        return Err("登记簿尚未初始化".to_string());
    };

    let mut guard = STATE.lock().map_err(|e| format!("登记簿锁失败: {e}"))?;
    if guard.is_none() {
        *guard = Some(read_head(&path)?);
    }
    let head = guard.as_ref().expect("上面刚填过");

    let seq = head.seq + 1;
    let prev = head.hash.clone();
    let ts = chrono::Local::now().to_rfc3339();
    let detail = detail.replace(['\n', '\r'], " ");
    let hash = digest(seq, &ts, kind, subject, &detail, &prev);

    let entry = Entry {
        seq,
        ts,
        kind: kind.to_string(),
        subject: subject.to_string(),
        detail,
        prev,
        hash: hash.clone(),
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建登记簿目录失败: {e}"))?;
    }
    let line = serde_json::to_string(&entry).map_err(|e| format!("序列化登记记录失败: {e}"))?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("打开登记簿失败: {e}"))?;
    writeln!(file, "{line}").map_err(|e| format!("写入登记簿失败: {e}"))?;
    // 立即落盘：登记簿的意义是"事后能查"，攒在页缓存里掉电就没了
    file.flush().map_err(|e| format!("刷新登记簿失败: {e}"))?;

    *guard = Some(ChainHead { seq, hash: hash.clone() });
    Ok(hash)
}

/// 读最后一条的序号与哈希
fn read_head(path: &std::path::Path) -> Result<ChainHead, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        // 文件还不存在 = 空链
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ChainHead {
                seq: 0,
                hash: String::new(),
            })
        }
        Err(e) => return Err(format!("读取登记簿失败: {e}")),
    };
    let last = text.lines().rev().find(|l| !l.trim().is_empty());
    let Some(last) = last else {
        return Ok(ChainHead {
            seq: 0,
            hash: String::new(),
        });
    };
    let entry: Entry =
        serde_json::from_str(last).map_err(|e| format!("登记簿末行损坏: {e}"))?;
    Ok(ChainHead {
        seq: entry.seq,
        hash: entry.hash,
    })
}

/// 核对整条链
///
/// 逐条重算哈希并检查 `prev` 是否接得上。第一处不一致即停——后面的记录已经不可信，
/// 继续报只会把真正的问题埋进一长串"也对不上"里。
///
/// # 返回值
/// 核对结果；链文件不存在视为"空链，完整"
pub fn verify() -> Result<VerifyReport, String> {
    let Some(path) = chain_file() else {
        return Err("登记簿尚未初始化".to_string());
    };
    let path_str = path.to_string_lossy().to_string();

    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(VerifyReport {
                entries: 0,
                head: String::new(),
                ok: true,
                broken_at: 0,
                reason: String::new(),
                path: path_str,
            })
        }
        Err(e) => return Err(format!("读取登记簿失败: {e}")),
    };

    let mut prev = String::new();
    let mut count: u64 = 0;
    for (idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        count += 1;
        let entry: Entry = match serde_json::from_str(line) {
            Ok(e) => e,
            Err(e) => {
                return Ok(VerifyReport {
                    entries: count,
                    head: prev,
                    ok: false,
                    broken_at: idx as u64 + 1,
                    reason: format!("第 {} 行不是合法记录（{}）", idx + 1, e),
                    path: path_str,
                })
            }
        };

        // 序号必须连续：中间被删一条，序号会跳
        if entry.seq != count {
            return Ok(VerifyReport {
                entries: count,
                head: prev,
                ok: false,
                broken_at: count,
                reason: format!("序号不连续：期望 {}，实际 {}", count, entry.seq),
                path: path_str,
            });
        }
        if entry.prev != prev {
            return Ok(VerifyReport {
                entries: count,
                head: prev,
                ok: false,
                broken_at: count,
                reason: "与前一条接不上（中间有记录被删或改动）".to_string(),
                path: path_str,
            });
        }
        let expect = digest(
            entry.seq,
            &entry.ts,
            &entry.kind,
            &entry.subject,
            &entry.detail,
            &entry.prev,
        );
        if expect != entry.hash {
            return Ok(VerifyReport {
                entries: count,
                head: prev,
                ok: false,
                broken_at: count,
                reason: "本条内容与哈希不符（记录被改动）".to_string(),
                path: path_str,
            });
        }
        prev = entry.hash.clone();
    }

    Ok(VerifyReport {
        entries: count,
        head: prev,
        ok: true,
        broken_at: 0,
        reason: String::new(),
        path: path_str,
    })
}

/// 把当前链头另存成一个小文件
///
/// 用途：用户可以把链头（`序号 + 哈希`）抄到别处或发给别人。之后即使整份链被
/// 重写，只要链头对不上，就能发现"这不是原来那条链"。这是没有可信第三方时
/// 唯一可行的"外部锚点"。
///
/// # 返回值
/// 写入的文件路径
pub fn export_head(dest_dir: &std::path::Path) -> Result<String, String> {
    let report = verify()?;
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建目录失败: {e}"))?;
    let file = dest_dir.join(format!(
        "readflow-chain-head-{}.txt",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let body = format!(
        "ReadFlow 台账登记簿链头\n\
         记录条数: {}\n\
         链头哈希: {}\n\
         导出时间: {}\n\n\
         说明：这份文件只证明「导出时链有多少条、最后一条的哈希是什么」。\n\
         之后若整份登记簿被重写，链头会与这里对不上。\n",
        report.entries,
        if report.head.is_empty() {
            "（空链）"
        } else {
            &report.head
        },
        chrono::Local::now().to_rfc3339(),
    );
    std::fs::write(&file, body).map_err(|e| format!("写入链头文件失败: {e}"))?;
    Ok(file.to_string_lossy().to_string())
}

/// 单条记录的摘要
///
/// 输入是**规范化字段串**（字段顺序固定、不含 JSON 标点），不是 JSON 文本：
/// JSON 的键序与空白会随序列化实现漂移，那会造成"内容没变但校验失败"的假报警。
fn digest(seq: u64, ts: &str, kind: &str, subject: &str, detail: &str, prev: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(seq.to_string().as_bytes());
    hasher.update(b"\x1f");
    hasher.update(ts.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(kind.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(subject.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(detail.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(prev.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个测试用独立目录：`AUDIT_DIR` 是进程级单例，测试之间会互相污染，
    /// 因此这里不初始化全局状态，直接构造一条临时链来测纯逻辑。
    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "readflow-audit-{}-{}-{}",
            tag,
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录失败");
        dir
    }

    /// 摘要对同样输入稳定，对改动敏感
    #[test]
    fn digest_is_stable_and_sensitive() {
        let a = digest(1, "t", "thesis", "thesis:1", "改置信 60→50", "");
        let b = digest(1, "t", "thesis", "thesis:1", "改置信 60→50", "");
        assert_eq!(a, b, "同样输入必须得到同样哈希");
        let c = digest(1, "t", "thesis", "thesis:1", "改置信 60→55", "");
        assert_ne!(a, c, "内容变了哈希必须变");
        let d = digest(2, "t", "thesis", "thesis:1", "改置信 60→50", "");
        assert_ne!(a, d, "序号变了哈希必须变");
    }

    /// 链式校验：正常链通过，改一条即断
    #[test]
    fn chain_detects_tampering() {
        let dir = tmp_dir("tamper");
        let path = dir.join("chain.jsonl");

        // 手工造三条记录，走与 record 相同的摘要算法
        let mut prev = String::new();
        let mut lines = Vec::new();
        for seq in 1..=3u64 {
            let ts = format!("2026-12-0{}T10:00:00+08:00", seq);
            let detail = format!("第 {seq} 条");
            let hash = digest(seq, &ts, "thesis", "thesis:1", &detail, &prev);
            let entry = Entry {
                seq,
                ts,
                kind: "thesis".to_string(),
                subject: "thesis:1".to_string(),
                detail,
                prev: prev.clone(),
                hash: hash.clone(),
            };
            lines.push(serde_json::to_string(&entry).unwrap());
            prev = hash;
        }
        std::fs::write(&path, lines.join("\n") + "\n").expect("写链失败");

        // 正常链：逐条重算应当通过
        let mut check_prev = String::new();
        for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
            let e: Entry = serde_json::from_str(line).unwrap();
            assert_eq!(e.seq, i as u64 + 1);
            assert_eq!(e.prev, check_prev);
            assert_eq!(
                digest(e.seq, &e.ts, &e.kind, &e.subject, &e.detail, &e.prev),
                e.hash
            );
            check_prev = e.hash;
        }

        // 改动中间那条的内容：哈希立刻对不上
        let tampered = std::fs::read_to_string(&path)
            .unwrap()
            .replace("第 2 条", "第 2 条改过了");
        let bad: Entry = serde_json::from_str(tampered.lines().nth(1).unwrap()).unwrap();
        assert_ne!(
            digest(bad.seq, &bad.ts, &bad.kind, &bad.subject, &bad.detail, &bad.prev),
            bad.hash,
            "内容被改后哈希必须对不上"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 删掉中间一条：后一条的 prev 接不上
    #[test]
    fn chain_detects_deletion() {
        let mut prev = String::new();
        let mut entries = Vec::new();
        for seq in 1..=3u64 {
            let ts = format!("2026-12-0{}T10:00:00+08:00", seq);
            let detail = format!("第 {seq} 条");
            let hash = digest(seq, &ts, "thesis", "thesis:1", &detail, &prev);
            entries.push(Entry {
                seq,
                ts,
                kind: "thesis".to_string(),
                subject: "thesis:1".to_string(),
                detail,
                prev: prev.clone(),
                hash: hash.clone(),
            });
            prev = hash;
        }
        // 去掉第 2 条
        let left = [entries[0].clone(), entries[2].clone()];
        assert_eq!(left[1].seq, 3, "序号会跳，说明中间少了");
        assert_ne!(left[1].prev, left[0].hash, "prev 接不上");
    }
}
