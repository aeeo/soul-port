#!/usr/bin/env bash
# 组装 SoulPort.app：Swift 产物 + 桌面 MCP 适配程序 + Info.plist。
# tools/mac-sign.mjs 的签名只保证本机可运行；分发需要开发者证书、公证与独立重新授权。
#
set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG=release
PRODUCT="SoulPort"
APP="build/$PRODUCT.app"
EXE="soul-port"
CLI="soul-port-cli"

echo "==> swift build -c $CONFIG"
swift build -c "$CONFIG"

# @@soul-app:mcp-build:begin
echo "==> cargo build --release --locked（MCP 适配程序）"
(cd mcp && cargo build --release --locked)
# @@soul-app:mcp-build:end

echo "==> assemble $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp ".build/$CONFIG/$EXE" "$APP/Contents/MacOS/$EXE"
cp ".build/$CONFIG/$CLI" "$APP/Contents/MacOS/$CLI"
cp Resources/Info.plist "$APP/Contents/Info.plist"

# @@soul-app:mcp-copy:begin
cp "mcp/target/release/soul-port-mcp" "$APP/Contents/MacOS/"
chmod +x "$APP/Contents/MacOS/soul-port-mcp"
# @@soul-app:mcp-copy:end

# 嵌套可执行文件先签，再签整个包 —— --nested 做的就是这件事。
node tools/icons/mac.mjs "$APP"
node tools/mac-sign.mjs "$APP" --nested

echo "built $APP"
echo "运行：open \"$APP\"    命令行：\"$APP/Contents/MacOS/$CLI\" list --json"