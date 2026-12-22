// release 版是 GUI 子系统，不弹控制台；--show-panel / --selftest 的日志见 app.rs 的说明。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    soul_port_core::app::run(args);
}
