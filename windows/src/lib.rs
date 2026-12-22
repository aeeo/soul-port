//! SoulPort 的 Windows 实现核心。
//!
//! 采样、分组、守卫、结束进程与报告只写一份：GUI 命令、CLI 与测试都调用这里。
//! macOS 仍是独立的 Swift 实现，本 crate 不参与 macOS 构建。

pub mod cli;
pub mod grouping;
pub mod guard;
pub mod kill;
pub mod model;
pub mod report;
pub mod sampler;

#[cfg(windows)]
pub mod win;

#[cfg(all(windows, feature = "gui"))]
pub mod app;

/// 版本号的唯一事实源是 `Sources/SoulPortCore/Version.swift`，构建脚本注入。
pub const VERSION: &str = env!("SOUL_PORT_VERSION");

/// 与 macOS 一致的 bundle identifier。
pub const APP_ID: &str = "space.soul.port";

/// 应用形态标记：Windows 是 Tauri 2 + Rust。
pub const SHAPE: &str = "tauri";
