// release 构建声明为 GUI 子系统，双击启动时不再弹控制台黑框；
// debug 构建保留控制台，方便 cargo run / tauri dev 时看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg_attr(mobile, tauri::mobile_entry_point)]
fn main() {
    readflow_lib::run();
}
