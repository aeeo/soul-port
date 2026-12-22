#!/usr/bin/env bash
# 组装可分发产物：dist/SoulPort-<版本>.zip、.dmg 与 SHA256SUMS。
#
# 无 Developer ID，只做本机签名（ad-hoc）；首次打开需要在系统设置里放行。
#
# 环境变量：
#   UNIVERSAL=1        同时含 arm64 与 x86_64（默认 1；MCP helper 也一并 lipo）
#   BUILD_NUMBER=n     写入 CFBundleVersion（CI 用提交数）
#   EXPECTED_VERSION=  与 Version.swift 不一致时失败（tag 校验用）
#   SWIFT_FLAGS=""     透传给 swift build（沙箱里跑加 --disable-sandbox）

set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(sed -n 's/.*static let value = "\(.*\)".*/\1/p' Sources/SoulPortCore/Version.swift | head -1)"
if [ -z "$VERSION" ]; then
  echo "error: 未能从 Version.swift 读出版本号" >&2
  exit 1
fi
if [ -n "${EXPECTED_VERSION:-}" ] && [ "$EXPECTED_VERSION" != "$VERSION" ]; then
  echo "error: tag 版本 ${EXPECTED_VERSION} 与 Version.swift ${VERSION} 不一致" >&2
  exit 1
fi

export UNIVERSAL="${UNIVERSAL:-1}"
if [ "$UNIVERSAL" != "1" ]; then
  echo "error: 发布包必须是通用二进制，UNIVERSAL 只能是 1（当前 $UNIVERSAL）" >&2
  exit 1
fi
./scripts/build-app.sh release

APP="build/SoulPort.app"
for BIN in "$APP/Contents/MacOS/soul-port" "$APP/Contents/MacOS/soul-port-cli" "$APP/Contents/MacOS/soul-port-mcp"; do
  if [ ! -x "$BIN" ]; then
    echo "error: $BIN 不存在" >&2
    exit 1
  fi
  ARCHS="$(lipo -archs "$BIN")"
  case " $ARCHS " in *" arm64 "*) ;; *) echo "error: $BIN 缺 arm64：$ARCHS" >&2; exit 1 ;; esac
  case " $ARCHS " in *" x86_64 "*) ;; *) echo "error: $BIN 缺 x86_64：$ARCHS" >&2; exit 1 ;; esac
done
test "$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")" = "$VERSION" \
  || { echo "error: Info.plist 版本与 Version.swift 不一致" >&2; exit 1; }

rm -rf dist
mkdir -p dist
ditto -c -k --sequesterRsrc --keepParent "$APP" "dist/SoulPort-${VERSION}.zip"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/SoulPort.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create \
  -volname "SoulPort" \
  -srcfolder "$STAGE" \
  -ov -format UDZO \
  "dist/SoulPort-${VERSION}.dmg" >/dev/null

(
  cd dist
  shasum -a 256 ./*.zip ./*.dmg > SHA256SUMS
)

echo "packaged ${VERSION}（${ARCHS}，构建号 $(plutil -extract CFBundleVersion raw -o - "$APP/Contents/Info.plist")）"
ls -lh dist
echo "note: ad-hoc 签名，未公证；首次打开需在系统设置里放行一次。"
