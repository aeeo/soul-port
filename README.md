# SoulPort · 端口查看器

启动开发服务器时发现端口被占用？从菜单栏按工作目录找到对应进程，复制端口或打开本地页面。

**macOS 14+** · [AGPL-3.0-only](LICENSE) · [灵魂软件工厂](https://soul.wamodel.com/)

[下载预览版](https://github.com/aeeo/soul-port/releases/latest) · [从源码构建](#从源码构建) · [在线体验](https://soul.wamodel.com/#port) · [提交需求](mailto:hearhear@foxmail.com)

[![SoulPort 网页交互演示（示例数据）](docs/demo.gif)](https://soul.wamodel.com/#port)

*动图取自网页演示，使用示例数据。点击图片可以亲自试用。*

## 安装

到 [Releases](https://github.com/aeeo/soul-port/releases/latest) 下载 `SoulPort-<版本>.zip` 或 `.dmg`（arm64 + x86_64），解压或打开后把应用拖进「应用程序」。

预览包是 ad-hoc 签名、未公证的：首次打开会被 Gatekeeper 拦下，需要到「系统设置 → 隐私与安全性」点「仍要打开」，或在 Finder 里右键 App →「打开」→「仍要打开」。升级后可能需要重新授权。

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

## 找出占用 3000 端口的进程

点开菜单栏的端口计数，按工作目录查看端口、PID 和命令行。同一端口有多个监听者时会逐行列出。也可以直接在终端查询。

```bash
build/SoulPort.app/Contents/MacOS/soul-port-cli find 3000 --json
```

- **复制与打开**　复制端口号，或在浏览器打开对应的 localhost 地址。
- **结束进程**　核对 PID、目录和命令行后再确认。优先用 TERM 正常退出，KILL 会强制终止，可能丢失未保存的工作。
- **可见范围**　按需采样 TCP 监听端口。系统权限会限制可见的进程。命令行可能包含敏感参数，分享截图前请先检查。

## 反馈与许可

欢迎把使用场景和想要的功能发到 [hearhear@foxmail.com](mailto:hearhear@foxmail.com)，我们会在当天答复。提交问题时请注明 macOS 版本，并移除日志中的个人信息。

本项目以 [GNU AGPL v3.0 only](LICENSE)（`AGPL-3.0-only`）发布。Copyright © 2026 aeeo。
