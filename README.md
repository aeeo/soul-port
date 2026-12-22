# SoulPort · 端口查看器

启动开发服务器时发现端口被占用？从菜单栏按工作目录找到对应进程，复制端口或打开本地页面。

**macOS 14+** · [AGPL-3.0-only](LICENSE) · [灵魂软件工厂](https://soul.wamodel.com/)

[下载预览版](https://github.com/aeeo/soul-port/releases/latest) · [在线体验](https://soul.wamodel.com/port/) · [从源码构建](#从源码构建) · [提交需求](mailto:hearhear@foxmail.com)

[![SoulPort 网页交互演示（示例数据）](docs/demo.gif)](https://soul.wamodel.com/port/)

*网页交互演示，使用示例数据。点击图片可以亲自试用。*

## 能做什么

- **按项目看端口**：菜单栏显示监听端口数；面板按工作目录分组，列出端口、PID、进程和命令行。同一端口有多个监听者时逐行列出。
- **复制或打开**：复制端口号，或用浏览器打开对应的 `http://localhost:<端口>`。
- **结束进程有守卫**：核对目录、PID 和命令行后确认。默认发 TERM 让进程正常退出；KILL 会强制终止，可能丢失未保存的工作。
- **只在本地**：只枚举当前用户能读到的进程，不需要 sudo，不联网、无遥测。

## 安装

到 [Releases](https://github.com/aeeo/soul-port/releases/latest) 下载 `SoulPort-<版本>.zip` 或 `.dmg`（arm64 + x86_64），解压或打开后把应用拖进「应用程序」。要求 macOS 14 或更高版本。

预览包是 ad-hoc 签名、未公证的：首次打开会被 Gatekeeper 拦下，需要到「系统设置 → 隐私与安全性」点「仍要打开」，或在 Finder 里右键 App →「打开」→「仍要打开」。升级后可能需要重新授权。

发布页同时提供 `SHA256SUMS`；下载后可在文件所在目录运行 `shasum -a 256 -c SHA256SUMS --ignore-missing` 校验。

## 第一次使用

点开菜单栏的端口计数，就会看到按工作目录分组的监听端口。面板里可以刷新采样；选中一行后复制端口、打开本地页面，或向该进程发送信号。

也可以直接在终端查询：

```bash
build/SoulPort.app/Contents/MacOS/soul-port-cli list
build/SoulPort.app/Contents/MacOS/soul-port-cli find 3000 --json
build/SoulPort.app/Contents/MacOS/soul-port-cli kill --port 3000 --yes
```

- 同一个端口有多个 pid 时，`kill --port` 会拒绝，请改用 `--pid`。
- 端口来源是 `libproc` 采样；root 和其他用户的监听端口不可见，面板会显示有多少个进程读不到，不伪造行。
- 命令行可能包含敏感参数（比如 token），分享截图或输出前先检查。
- 不带参数运行 `soul-port-cli` 会显示全部用法；`--json` 给脚本用。

## 权限与隐私

- 不需要辅助功能或屏幕录制权限；这只是对当前用户可见的 TCP 监听端口做采样。
- 应用只在本地读取进程与端口信息，不发起网络请求、不上传数据、不收集遥测；你点「打开」时浏览器才会访问对应的 localhost 地址。
- 端口信息不写入磁盘，面板每次重新采样。结束进程需要你在界面里确认，或给 CLI 显式传 `--yes`。

## 从源码构建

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

## 反馈与许可

欢迎把使用场景和想要的功能发到 [hearhear@foxmail.com](mailto:hearhear@foxmail.com)，我们会在当天答复。提交问题时请注明 macOS 版本，并移除日志中的个人信息。

本项目以 [GNU AGPL v3.0 only](LICENSE)（`AGPL-3.0-only`）发布。Copyright © 2026 aeeo。
