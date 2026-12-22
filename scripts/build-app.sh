#!/usr/bin/env bash
# 组装 SoulPort.app：Swift 产物 + 桌面 MCP 适配程序 + Info.plist。
# tools/mac-sign.mjs 的签名只保证本机可运行；分发需要开发者证书、公证与独立重新授权。
#
# 版本号唯一事实源是 Sources/SoulPortCore/Version.swift，这里读出来写进 Info.plist。
#
# 环境变量：
#   UNIVERSAL=1     同时构建 arm64 与 x86_64（发布包用；默认只构本机架构）
#   BUILD_NUMBER=n  覆盖 CFBundleVersion
#   SWIFT_FLAGS=""  追加给 swift build 的参数（沙箱里跑需要）
set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG="${1:-release}"
PRODUCT="SoulPort"
APP="build/$PRODUCT.app"
EXE="soul-port"
CLI="soul-port-cli"

VERSION="$(sed -n 's/.*static let value = "\(.*\)".*/\1/p' Sources/SoulPortCore/Version.swift | head -1)"
BUILD_NUMBER="${BUILD_NUMBER:-1}"
if [ -z "$VERSION" ]; then
  echo "error: 未能从 Version.swift 读出版本号" >&2
  exit 1
fi

SWIFT_ARGS="-c $CONFIG"
if [ "${UNIVERSAL:-0}" = "1" ]; then
  SWIFT_ARGS="$SWIFT_ARGS --arch arm64 --arch x86_64"
fi
if [ -n "${SWIFT_FLAGS:-}" ]; then
  SWIFT_ARGS="$SWIFT_ARGS $SWIFT_FLAGS"
fi

echo "==> swift build $SWIFT_ARGS"
swift build $SWIFT_ARGS
BIN_DIR="$(swift build $SWIFT_ARGS --show-bin-path)"

# @@soul-app:mcp-build:begin
echo "==> cargo build --release --locked（MCP 适配程序）"
if [ "${UNIVERSAL:-0}" = "1" ]; then
  (cd mcp && cargo build --release --locked --target aarch64-apple-darwin)
  (cd mcp && cargo build --release --locked --target x86_64-apple-darwin)
  mkdir -p mcp/target/release
  lipo -create \
    mcp/target/aarch64-apple-darwin/release/soul-port-mcp \
    mcp/target/x86_64-apple-darwin/release/soul-port-mcp \
    -output mcp/target/release/soul-port-mcp
else
  (cd mcp && cargo build --release --locked)
fi
# @@soul-app:mcp-build:end

echo "==> assemble $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN_DIR/$EXE" "$APP/Contents/MacOS/$EXE"
cp "$BIN_DIR/$CLI" "$APP/Contents/MacOS/$CLI"
cp Resources/Info.plist "$APP/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$BUILD_NUMBER" "$APP/Contents/Info.plist"

# @@soul-app:mcp-copy:begin
cp "mcp/target/release/soul-port-mcp" "$APP/Contents/MacOS/"
chmod +x "$APP/Contents/MacOS/soul-port-mcp"
# @@soul-app:mcp-copy:end

# 嵌套可执行文件先签，再签整个包 —— --nested 做的就是这件事。
node tools/icons/mac.mjs "$APP"
node tools/mac-sign.mjs "$APP" --nested

echo "built $APP"
echo "版本 ${VERSION}，构建号 ${BUILD_NUMBER}"
echo "运行：open \"$APP\"    命令行：\"$APP/Contents/MacOS/$CLI\" list --json"
