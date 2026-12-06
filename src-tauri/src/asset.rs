//! 笔记附件协议：`readflow-asset://local/<相对笔记根目录的路径>`
//!
//! # 为什么需要自定义协议
//! WebView 把 Markdown 里的相对图片路径解析到应用自身的 origin，那里没有笔记目录
//! 里的文件。Tauri 自带的 `assetProtocol` 不行——它的 scope 是**静态配置**，而笔记
//! 根目录是用户在运行时选的：要么每次切目录都动态增删 scope（漏一步就是一片裂图），
//! 要么开一个宽 scope（等于把整块盘交给 WebView）。
//!
//! 自定义协议在 Rust 侧一处收口，切目录零维护。
//!
//! # 安全边界（三条，缺一不可）
//! 1. **路径必须在笔记根目录内**：复用 [`crate::notes::safe_join`] 的规则（拒绝绝对
//!    路径、拒绝 `..`、拼完再 `starts_with` 复核）；
//! 2. **只读**：只做 `fs::read`，不写、不列目录、不返回元信息；
//! 3. **扩展名白名单**：只认图片。没有这一条，`readflow-asset://local/notes.md`
//!    就能把任意文本文件读进 WebView。
//!
//! 单文件上限 [`MAX_BYTES`]：一张 200 MB 的图不该让整个界面卡住。
//!
//! # 与前端的分工
//! 前端（`src/utils/md/assetUrl.ts`）只负责把相对路径拼成协议 URL 并做百分号编码；
//! 真正的放行判断全在这里。前端被绕过也读不到别的文件。

use std::path::Path;

use tauri::http::{Request, Response, StatusCode};

use crate::notes;

/// 协议名（与 `lib.rs` 的注册、前端 `ASSET_PREFIX` 三处必须一致）
pub const SCHEME: &str = "readflow-asset";

/// 单张图片的大小上限（32 MB）
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// 允许通过协议读取的扩展名
///
/// 只有图片。SVG 也在内：它在 `<img>` 里不会执行脚本，作为图标 / 示意图很常见。
const ALLOWED_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];

/// 扩展名是否在白名单内（附件落盘与协议读取共用一份判断）
pub(crate) fn is_allowed_ext(ext: &str) -> bool {
    ALLOWED_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

/// 扩展名 → MIME
fn mime_of(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// 百分号解码（只处理 `%XX`，其余原样）
///
/// 不引 `percent-encoding` 依赖：需求只有这一处，十几行足够，也免得多一个
/// 与 Tauri 传递依赖版本打架的可能。
fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let v = u8::from_str_radix(hex, 16).ok()?;
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// 从请求 URI 里取出「相对笔记根目录的路径」
///
/// `readflow-asset://local/a/b.png` 与 Windows 上 WebView2 的
/// `http://readflow-asset.localhost/a/b.png` 都只看 path 部分，host 不参与判断——
/// 协议处理器本身只挂在这个 scheme 上，host 是谁都不影响安全性。
fn rel_of_uri(uri: &tauri::http::Uri) -> Option<String> {
    let raw = uri.path().trim_start_matches('/');
    if raw.is_empty() {
        return None;
    }
    let decoded = percent_decode(raw)?;
    // 反斜杠统一成正斜杠：Windows 上手写路径可能带 `\`
    Some(decoded.replace('\\', "/"))
}

/// 读一张图片
///
/// # 返回值
/// * `Ok((mime, bytes))` - 可以返回给 WebView
/// * `Err(msg)` - 拒绝原因（写进响应体，方便排查，不泄露绝对路径）
async fn read_asset(root: &Path, rel: &str) -> Result<(&'static str, Vec<u8>), String> {
    let abs = notes::safe_join(root, rel)?;
    let ext = abs
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ALLOWED_EXTS.contains(&ext.as_str()) {
        return Err(format!("不支持的文件类型：{}", ext));
    }
    let meta = tokio::fs::metadata(&abs)
        .await
        .map_err(|e| format!("读取失败：{}", e))?;
    if !meta.is_file() {
        return Err("不是文件".to_string());
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("文件过大（上限 {} MB）", MAX_BYTES / 1024 / 1024));
    }
    let bytes = tokio::fs::read(&abs)
        .await
        .map_err(|e| format!("读取失败：{}", e))?;
    Ok((mime_of(&ext), bytes))
}

/// 构造一个纯文本响应（拒绝时用）
fn text_response(code: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(code)
        .header("content-type", "text/plain; charset=utf-8")
        .body(msg.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// 处理一次协议请求
///
/// 交给 `tauri::async_runtime::spawn` 执行：协议处理器是同步回调，而这里要读库
/// （拿笔记根目录）和读盘，都是异步操作。
pub async fn respond(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(rel) = rel_of_uri(request.uri()) else {
        return text_response(StatusCode::BAD_REQUEST, "路径无效");
    };
    let pool = match crate::db_pool().await {
        Ok(p) => p,
        Err(e) => return text_response(StatusCode::SERVICE_UNAVAILABLE, &e),
    };
    let root = match notes::root(&pool).await {
        Ok(Some(r)) => r,
        Ok(None) => return text_response(StatusCode::NOT_FOUND, "未配置笔记目录"),
        Err(e) => return text_response(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    match read_asset(&root, &rel).await {
        Ok((mime, body)) => Response::builder()
            .status(StatusCode::OK)
            .header("content-type", mime)
            // 笔记是用户可以随时改的文件，缓存会让改完的图仍旧显示旧的
            .header("cache-control", "no-cache")
            .body(body)
            .unwrap_or_else(|_| Response::new(Vec::new())),
        Err(e) => text_response(StatusCode::NOT_FOUND, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_handles_utf8() {
        assert_eq!(percent_decode("%E9%99%84%E4%BB%B6/a.png").unwrap(), "附件/a.png");
        assert_eq!(percent_decode("plain/a.png").unwrap(), "plain/a.png");
    }

    #[test]
    fn percent_decode_rejects_broken_escape() {
        assert!(percent_decode("%zz").is_none());
        assert!(percent_decode("%E9").is_none());
    }

    #[test]
    fn mime_covers_whitelist() {
        for ext in ALLOWED_EXTS {
            assert_ne!(mime_of(ext), "application/octet-stream", "{} 没有 MIME", ext);
        }
    }

    #[tokio::test]
    async fn read_asset_rejects_non_image_and_escape() {
        let dir = std::env::temp_dir().join(format!("rf-asset-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("b.md"), b"x").unwrap();

        assert!(read_asset(&dir, "a.png").await.is_ok());
        // 扩展名不在白名单
        assert!(read_asset(&dir, "b.md").await.is_err());
        // 越界
        assert!(read_asset(&dir, "../etc/passwd").await.is_err());
        // 绝对路径
        assert!(read_asset(&dir, "/etc/passwd").await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
