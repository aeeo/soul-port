//! SoulPort 的 MCP 适配程序（stdio）。
//!
//! 它只做一件事：把 MCP 工具调用换成一次应用 CLI 调用，再把 JSON 结果原样返回。
//! 业务实现、采样与守卫都在应用里（macOS 是 Swift，Windows 是 Rust），这里不重复实现，
//! 也不启动后台引擎。
//!
//! 四个工具：soulport_list / soulport_find / soulport_kill / soulport_refresh。
//! 由 app-mcp 技能生成后改写；macOS 构建脚本把 release 产物复制进 .app 的 Contents/MacOS，
//! Windows 打包脚本把同名 helper 与 `soul-port-cli.exe` 并排放进便携版 zip。

use std::path::PathBuf;
use std::process::Command;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::schemars::JsonSchema;
use rmcp::{tool, tool_handler, tool_router, ServerHandler, ServiceExt};
use serde::Deserialize;

const APP_ID: &str = "space.soul.port";
const CLI_NAME: &str = "soul-port-cli";

fn requested(flag: &str) -> bool {
    std::env::args().skip(1).any(|a| a == flag)
}

#[derive(Clone)]
struct Server {
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct EmptyArgs {}

#[derive(Debug, Deserialize, JsonSchema)]
struct FindArgs {
    /// 要查的端口号（1–65535，host order）
    port: u16,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct KillArgs {
    /// 目标 pid；与 port 同时给出时必须指向同一条监听记录
    pid: Option<i32>,
    /// 目标端口；同一端口被多个 pid 监听时一律拒绝，要求改用 pid
    port: Option<u16>,
    /// TERM（默认）或 KILL
    signal: Option<String>,
    /// 必须显式为 true；false 时返回 needsConfirm，不发送任何信号
    confirm: bool,
}

impl Server {
    fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl Server {
    #[tool(
        name = "soulport_list",
        description = "列出本机当前用户可见的 TCP 监听端口，按 cwd 分组，含 pid/进程/路径/命令行。只读。"
    )]
    async fn soulport_list(&self, Parameters(_): Parameters<EmptyArgs>) -> Result<String, String> {
        call_cli(&["list"])
    }

    #[tool(
        name = "soulport_find",
        description = "查一个端口当前由谁监听；没有匹配时返回错误字符串与 matches:[]。只读。"
    )]
    async fn soulport_find(&self, Parameters(args): Parameters<FindArgs>) -> Result<String, String> {
        if args.port == 0 {
            return Err("port 必须在 1–65535".to_string());
        }
        let port = args.port.to_string();
        call_cli(&["find", &port])
    }

    #[tool(
        name = "soulport_kill",
        description = "结束监听进程。走同一套守卫：系统进程（pid 0/1/4）、自身、非当前用户、非监听、pid+port 不匹配、同端口多 pid 都会拒绝。confirm 必须为 true；signal 取 TERM 或 KILL（macOS 是信号，Windows 两者都通过 TerminateProcess 强制结束）；killed 只表示调用成功，verified 才表示端口已消失。"
    )]
    async fn soulport_kill(&self, Parameters(args): Parameters<KillArgs>) -> Result<String, String> {
        if !args.confirm {
            return Err(
                "{\"version\":1,\"error\":{\"code\":\"bad-request\",\"reason\":\"needsConfirm\",\"pid\":null,\"port\":null,\"pids\":null}}"
                    .to_string(),
            );
        }
        if args.pid.is_none() && args.port.is_none() {
            return Err("kill 需要 pid 或 port".to_string());
        }
        if args.port == Some(0) {
            return Err("port 必须在 1–65535".to_string());
        }
        let mut argv: Vec<String> = vec!["kill".to_string()];
        if let Some(pid) = args.pid {
            argv.push("--pid".to_string());
            argv.push(pid.to_string());
        }
        if let Some(port) = args.port {
            argv.push("--port".to_string());
            argv.push(port.to_string());
        }
        argv.push("--signal".to_string());
        argv.push(args.signal.unwrap_or_else(|| "TERM".to_string()).to_uppercase());
        argv.push("--yes".to_string());
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        call_cli(&refs)
    }

    #[tool(
        name = "soulport_refresh",
        description = "强制重新采样一次并返回与 list 相同的报告；语义是刷新，不读缓存。"
    )]
    async fn soulport_refresh(&self, Parameters(_): Parameters<EmptyArgs>) -> Result<String, String> {
        call_cli(&["list"])
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {}

/// 解析 CLI 路径：打包后与适配程序同目录（macOS 的 .app Contents/MacOS、Windows 便携目录）；
/// 开发构建可用 SOUL_APP_CLI 覆盖。
fn cli_path() -> Result<PathBuf, String> {
    if let Ok(value) = std::env::var("SOUL_APP_CLI") {
        if !value.trim().is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let exe = std::env::current_exe().map_err(|e| format!("取自身路径失败：{e}"))?;
    let dir = exe.parent().ok_or_else(|| "取自身目录失败".to_string())?;
    #[cfg(windows)]
    let name = format!("{CLI_NAME}.exe");
    #[cfg(not(windows))]
    let name = CLI_NAME.to_string();
    Ok(dir.join(name))
}

/// 调一次 CLI 并返回它的 JSON。业务失败以字符串错误返回，不伪装成成功结果。
fn call_cli(args: &[&str]) -> Result<String, String> {
    let path = cli_path()?;
    if !path.exists() {
        return Err(format!(
            "找不到应用 CLI：{}。开发构建请设置 SOUL_APP_CLI 或先跑构建脚本",
            path.display()
        ));
    }
    let output = Command::new(&path)
        .args(args)
        .arg("--json")
        .env("SOUL_APP_ID", APP_ID)
        .output()
        .map_err(|e| format!("启动 {} 失败：{e}", path.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() {
        if !stdout.is_empty() {
            return Err(stdout);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("{} 退出码 {:?}", path.display(), output.status.code())
        } else {
            stderr
        });
    }
    serde_json::from_str::<serde_json::Value>(&stdout)
        .map_err(|e| format!("CLI 输出不是 JSON：{e}"))?;
    Ok(stdout)
}

fn print_declaration() -> i32 {
    let tools: Vec<serde_json::Value> = Server::new()
        .tool_router
        .list_all()
        .iter()
        .map(|t| {
            serde_json::json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.input_schema,
            })
        })
        .collect();
    match serde_json::to_string_pretty(&tools) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("[mcp] 工具声明序列化失败：{e}");
            1
        }
    }
}

fn main() {
    if requested("--mcp-list") {
        std::process::exit(print_declaration());
    }
    if !requested("--mcp-stdio") {
        eprintln!("[mcp] 用法：soul-port-mcp --mcp-stdio | --mcp-list");
        std::process::exit(2);
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("[mcp] 建 tokio runtime 失败：{e}");
            std::process::exit(1);
        }
    };
    let code = runtime.block_on(async move {
        let service = match Server::new().serve(rmcp::transport::stdio()).await {
            Ok(service) => service,
            Err(e) => {
                eprintln!("[mcp] 握手失败：{e}");
                return 1;
            }
        };
        match service.waiting().await {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("[mcp] 服务异常结束：{e}");
                1
            }
        }
    });
    std::process::exit(code);
}
