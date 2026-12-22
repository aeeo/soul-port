# SoulPort · 端口查看器

启动开发服务器时发现端口被占用？从菜单栏（macOS）或系统托盘（Windows）按工作目录找到对应进程，复制端口或打开本地页面。

**macOS 14+** · **Windows 10 1903+ / Windows 11（x64，需 WebView2 Runtime）** · [AGPL-3.0-only](LICENSE) · [灵魂软件工厂](https://soul.wamodel.com/)

[下载预览版](https://github.com/aeeo/soul-port/releases/latest) · [在线体验](https://soul.wamodel.com/port/) · [从源码构建](#从源码构建) · [提交需求](mailto:hearhear@foxmail.com)

[![SoulPort 网页交互演示（示例数据）](docs/demo.gif)](https://soul.wamodel.com/port/)

*网页交互演示，使用示例数据。点击图片可以亲自试用。*

## 能做什么

- **按项目看端口**：菜单栏 / 托盘显示当前用户可见的监听端口数；面板按工作目录分组，列出端口、PID、进程和命令行。同一端口有多个监听者时逐行列出。
- **复制或打开**：复制端口号，或用浏览器打开对应的 `http://localhost:<端口>`。
- **结束进程有守卫**：核对目录、PID 和命令行后确认。macOS 默认发 TERM 让进程正常退出，KILL 会强制终止；Windows 没有 TERM/KILL，两者都会强制结束进程，可能丢失未保存的工作。
- **只在本地**：只枚举当前用户能读到的进程，不需要 sudo 或管理员权限，不联网、无遥测。

## 安装

### macOS

到 [Releases](https://github.com/aeeo/soul-port/releases/latest) 下载 `SoulPort-<版本>.zip` 或 `.dmg`（arm64 + x86_64），解压或打开后把应用拖进「应用程序」。要求 macOS 14 或更高版本。

预览包是 ad-hoc 签名、未公证的：首次打开会被 Gatekeeper 拦下，需要到「系统设置 → 隐私与安全性」点「仍要打开」，或在 Finder 里右键 App →「打开」→「仍要打开」。升级后可能需要重新授权。

发布页同时提供 `SHA256SUMS`；下载后可在文件所在目录运行 `shasum -a 256 -c SHA256SUMS --ignore-missing` 校验。

### Windows

到 [Releases](https://github.com/aeeo/soul-port/releases/latest) 下载 `SoulPort-<版本>-windows-x64.zip`，解压到任意目录后运行 `soul-port.exe`，不需要安装。

- 仅支持 Windows 10 1903+ / Windows 11 的 **x64**；不提供 ARM64、MSI、自动更新。
- 预览包**未签名**：首次运行会被 SmartScreen 拦下，点「更多信息」→「仍要运行」。
- 需要 **Microsoft Edge WebView2 Runtime**：Windows 11 自带；Windows 10 通常随 Edge 已安装，缺失时请从[微软官网](https://developer.microsoft.com/microsoft-edge/webview2/)安装。
- 包内 exe 已静态链接 C 运行库，不需要另装 VC++ Redistributable。
- 包内有 `soul-port.exe`（托盘应用）、`soul-port-cli.exe`（命令行）、`soul-port-mcp.exe`（MCP 适配程序）、`README.txt` 与 `LICENSE`。
- 发布页同时提供 `SHA256SUMS-windows-x64`；下载后可在 PowerShell 里核对：

```powershell
Get-FileHash .\SoulPort-<版本>-windows-x64.zip -Algorithm SHA256
# 与 SHA256SUMS-windows-x64 中那一行比对
```

Windows 版主要在 Windows 11 x64 上开发与验证；Windows 10 1903+ 使用同一套 Win32 API，欢迎反馈问题。

## 第一次使用

### macOS

点开菜单栏的端口计数，就会看到按工作目录分组的监听端口。面板里可以刷新采样；选中一行后复制端口、打开本地页面，或向该进程发送信号。

也可以在终端查询：

```bash
build/SoulPort.app/Contents/MacOS/soul-port-cli list
build/SoulPort.app/Contents/MacOS/soul-port-cli find 3000 --json
build/SoulPort.app/Contents/MacOS/soul-port-cli kill --port 3000 --yes
```

### Windows

`build\windows-x64\soul-port.exe` 正常启动只显示托盘图标，悬停提示当前可见的监听端口数；**左键点击托盘图标**采样一次并弹出面板，**右键菜单**有「打开面板 / 刷新 / 退出」。面板无边框、无任务栏，点击面板外部会自动收起。

面板里可以刷新采样；每行可以复制端口、打开本地页面，或二次确认后强制结束进程。不可结束的行会禁用按钮并说明原因（系统进程、自身进程、其他用户、已不在监听等）。

命令行在同一目录：

```powershell
.\build\windows-x64\soul-port-cli.exe list
.\build\windows-x64\soul-port-cli.exe find 3000 --json
.\build\windows-x64\soul-port-cli.exe kill --pid 1234 --signal TERM --yes --json
```

- 同一个端口有多个 pid 时，`kill --port` 会拒绝，请改用 `--pid`。
- macOS 的端口来源是 `libproc` 采样；Windows 是 `GetExtendedTcpTable` + 进程 token 的 SID。root / 其他用户的监听端口不可见，面板页脚与 `unavailable` 字段会显示隐藏了多少进程，不伪造行。
- 命令行可能包含敏感参数（比如 token），分享截图或输出前先检查。
- 不带参数运行 `soul-port-cli` 会显示全部用法；`--json` 给脚本用；`--version` 与 `Sources/SoulPortCore/Version.swift` 一致。
- Windows 的 `--signal` 只为兼容调用方而保留，实际一律是强制结束，详见下方「Windows 说明」。

## Windows 说明

- **可见范围**：只显示当前用户 SID 的 TCP 监听进程（`GetExtendedTcpTable(TCP_TABLE_OWNER_PID_LISTENER)` 枚举 IPv4 + IPv6，不枚举 UDP；进程 token 用 `OpenProcessToken` + `GetTokenInformation(TokenUser)` + `EqualSid` 与当前用户 SID 比较，不比较用户名）。其他用户与读不到 token 的进程不显示，计入 `unavailable`：`permission` 表示打不开 / 读不到 token，`other-user` 表示读得到但属于其他用户。不请求管理员权限。
- **守卫与验证看全系统原始监听表**：列表 / GUI 只显示当前用户 SID 的行，但 `kill` 的守卫、歧义判断与 `verified` 使用不按 SID 过滤的原始监听表。`--pid` 的进程若在原始表里但读不到 uid，按 `permission` 拒绝；`--port` 时同端口只要还有任意其他用户或系统 pid 监听就判 `ambiguous`（`error.pids` 列出全部 pid，不限于可见行）；`verified=true` 只在 1.5s 内重采样确认该端口不再被**任何 pid**（包括其他用户 / 系统进程）监听时为真。
- **字段**：JSON 形状与 macOS 一致（`version: 1`、camelCase、可选字段显式 `null`）。Windows 的 `uid` 是 SID 的稳定 32 位散列（同当前用户的所有行一致），另增 `sid` 字符串字段（只增不改）；`host` 里同样带 `sid`。
- **进程信息**：可执行路径与进程名用 `QueryFullProcessImageNameW`；命令行用 `NtQueryInformationProcess(ProcessCommandLineInformation)`，超过 512 字符截断；cwd 从 PEB 读取（x64 布局），读不到时为 `null`，分组按「cwd 优先，空 / 根路径退到可执行文件父目录，否则未知来源」兜底。
- **强杀语义**：Windows 没有 SIGTERM/SIGKILL。`--signal TERM|KILL` 仍被接受（兼容调用方），实际用 `OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)` + `TerminateProcess`；`TERM` 不会给进程清理机会。`killed=true` 只表示调用成功，`verified=true` 才表示 1.5 秒内用原始监听表重采样确认该端口不再被任何 pid 监听（其他用户 / 系统进程继续监听、子进程继承或服务立刻重启时都会是 `false`）。
- **守卫与拒绝**：`KillGuard` 是纯函数，拒绝 pid 0 / 1 / 4（System Idle、Windows 不使用的 pid 1、System）、自身、非当前用户、非监听、pid+port 不匹配；同端口多 pid（含其他用户 / 系统 pid）需改用 `--pid`。Windows 新增拒绝理由 `systemProcess`（pid 0 / 4；pid 1 仍是 `pid1`），退出码 5；读不到 uid 的隐藏 pid 按 `permission` 拒绝。
- **TOCTOU**：从采样到 `TerminateProcess` 之间有毫秒级窗口；这期间 PID 可能被系统复用，`TerminateProcess` 会作用到复用了同一 PID 的新进程。v1 接受并在此写明。
- **采样时机**：只在 App 启动、面板加载/打开、右键菜单「刷新」、CLI/MCP 调用、kill 前后发生；没有定时器、后台服务或常驻轮询。
- **验收开关**：`soul-port.exe --show-panel` 启动后采样并显示面板、保持运行（便于截图）；`--selftest` 显示面板、等界面完成一次采样后输出一行 JSON 并退出；`--log-file <路径>` 或环境变量 `SOUL_PORT_GUI_LOG` 把日志写入文件（release 是无控制台的 GUI 子系统，直接运行时 stdout 不可见）。
- **已知限制**：仅 x64、未签名；Windows 10 真机、多显示器 / 高 DPI 与其他用户会话未逐一验证；**32 位（WOW64）目标进程的 cwd 读不到**（只按 x64 PEB 布局读取，此时退回可执行文件父目录或未知来源）；受保护进程的 cwd / 命令行读不到时相应字段为 `null`；缺失 WebView2 Runtime 时启动会给出安装提示。

## 权限与隐私

- 不需要辅助功能或屏幕录制权限，也不需要管理员权限；这只是对当前用户可见的 TCP 监听端口做采样。
- 应用只在本地读取进程与端口信息，不发起网络请求、不上传数据、不收集遥测；你点「打开」时浏览器才会访问对应的 localhost 地址。
- 端口信息不写入磁盘，面板每次重新采样。结束进程需要你在界面里确认，或给 CLI 显式传 `--yes`。
- Windows 的 `--log-file` 只用于 `--show-panel` / `--selftest` 的验收日志，正常使用不写任何文件。

## 从源码构建

### macOS

需要 macOS 14 或更高版本、支持 Swift 6 的 Xcode 或 Command Line Tools、Rust 1.88 或更高版本及 Cargo、Node.js 24。以下命令从克隆仓库开始，在 Mac 上生成本机架构的应用。

```bash
git clone https://github.com/aeeo/soul-port.git
cd soul-port
swift test
bash scripts/build-app.sh
open build/SoulPort.app
```

构建脚本会在本机签名。找不到本地签名身份时使用 ad-hoc 签名，重新构建后可能需要重新授权。

应用里还带一个只做转发的 MCP 适配程序：`build/SoulPort.app/Contents/MacOS/soul-port-mcp --mcp-list` 列出四个工具（`soulport_list`、`soulport_find`、`soulport_kill`、`soulport_refresh`）；`--mcp-stdio` 启动 stdio 服务。

### Windows

需要 Windows 10 1903+ / Windows 11 x64、Rust 1.92 或更高版本（stable，MSVC 工具链；由锁定的 Tauri 2.13.1 决定 MSRV）与 MSVC Build Tools、Node.js 24、Microsoft Edge WebView2 Runtime（Windows 11 自带；Windows 10 通常随 Edge 已安装，缺失时从[微软官网](https://developer.microsoft.com/microsoft-edge/webview2/)安装）。

```powershell
git clone https://github.com/aeeo/soul-port.git
cd soul-port
cargo test --locked --manifest-path windows/Cargo.toml
node scripts/package-windows.mjs
.\build\windows-x64\soul-port.exe
```

- Windows 实现是独立的 Tauri 2 + Rust 工程，在 `windows/`（界面、CLI、采样与守卫核心）与 `mcp/`（现有 Rust MCP helper）；macOS 的 Swift 实现保持在 `Sources/`、`Package.swift`。
- Windows 便携版静态链接 C 运行库（`.cargo/config.toml` 里对 `x86_64-pc-windows-msvc` 设置 `+crt-static`），zip 不依赖 `VCRUNTIME140.dll`，也不需要另装 VC++ Redistributable；仍需要系统的 WebView2 Runtime。
- 图标：`windows/icons/icon.ico` 由 `Resources/AppIcon-16.png`、`AppIcon-32.png`、`AppIcon-64.png` 打包生成，供 Tauri 的 Windows 资源使用；托盘与面板继续使用 `Resources/AppIcon-32.png`。
- 打包脚本会构建 GUI、CLI 与 MCP helper，暂存到 `build/windows-x64/`（`soul-port.exe`、`soul-port-cli.exe`、`soul-port-mcp.exe`、`README.txt`、`LICENSE`），再生成 `dist/SoulPort-<版本>-windows-x64.zip` 与 `dist/SHA256SUMS-windows-x64`。版本号读取 `Sources/SoulPortCore/Version.swift`，并校验与 `windows/Cargo.toml`、`windows/tauri.conf.json` 一致。
- Windows 端 MCP 适配程序：`build\windows-x64\soul-port-mcp.exe --mcp-list` 列出同样四个工具，`--mcp-stdio` 启动 stdio 服务；它默认调用同目录的 `soul-port-cli.exe`，也可用环境变量 `SOUL_APP_CLI` 覆盖。MCP 客户端的 `command` 指向 `soul-port-mcp.exe`，`args` 为 `["--mcp-stdio"]`。

## 反馈与许可

欢迎把使用场景和想要的功能发到 [hearhear@foxmail.com](mailto:hearhear@foxmail.com)，我们会在当天答复。提交问题时请注明系统版本（macOS / Windows）与 SoulPort 版本，并移除日志中的个人信息。

本项目以 [GNU AGPL v3.0 only](LICENSE)（`AGPL-3.0-only`）发布。Copyright © 2026 aeeo。
