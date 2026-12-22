#!/usr/bin/env node
/**
 * 组装 Windows x64 未签名便携版：
 *   build/windows-x64/{soul-port.exe, soul-port-cli.exe, soul-port-mcp.exe, README.txt}
 *   dist/SoulPort-<版本>-windows-x64.zip
 *   dist/SHA256SUMS-windows-x64
 *
 * 只用 Node 内置模块与系统 cargo；不引入 npm 依赖。版本号唯一事实源是
 * Sources/SoulPortCore/Version.swift，并与 windows/Cargo.toml、windows/tauri.conf.json 校验一致。
 *
 * 环境变量：
 *   EXPECTED_VERSION=tag 去掉 v 后的版本；不一致时失败（release 用）。
 */

import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const EXPECTED_VERSION = process.env.EXPECTED_VERSION || '';

function fail(message) {
  console.error(`\n[package-windows] 失败：${message}`);
  process.exit(1);
}

function readVersion() {
  const swift = fs.readFileSync(path.join(ROOT, 'Sources/SoulPortCore/Version.swift'), 'utf8');
  const match = swift.match(/static let value = "([^"]+)"/);
  if (!match) fail('未能从 Sources/SoulPortCore/Version.swift 读出版本号');
  return match[1];
}

function run(command, args, options = {}) {
  console.log(`==> ${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, {
    cwd: ROOT,
    stdio: 'inherit',
    shell: false,
    ...options,
  });
  if (result.error) fail(`启动 ${command} 失败：${result.error.message}`);
  if (result.status !== 0) fail(`${command} 退出码 ${result.status}`);
}

function sha256(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex');
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let index = 0; index < 256; index += 1) {
    let value = index;
    for (let bit = 0; bit < 8; bit += 1) {
      value = value & 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
    }
    table[index] = value >>> 0;
  }
  return table;
})();

function crc32(buffer) {
  let crc = 0xffffffff;
  for (let index = 0; index < buffer.length; index += 1) {
    crc = CRC_TABLE[(crc ^ buffer[index]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function dosDateTime(date) {
  const year = Math.max(1980, date.getFullYear());
  const time = ((date.getHours() & 0x1f) << 11) | ((date.getMinutes() & 0x3f) << 5) | ((date.getSeconds() >> 1) & 0x1f);
  const day = (((year - 1980) & 0x7f) << 9) | (((date.getMonth() + 1) & 0x0f) << 5) | (date.getDate() & 0x1f);
  return { time, day };
}

// 最小 ZIP 写入器：deflate + CRC32，UTF-8 文件名；不依赖 npm 包或系统 tar。
function buildZip(entries) {
  const { time, day } = dosDateTime(new Date());
  const chunks = [];
  const central = [];
  let offset = 0;
  for (const entry of entries) {
    const name = Buffer.from(entry.name, 'utf8');
    const data = entry.data;
    const compressed = zlib.deflateRawSync(data, { level: 9 });
    const crc = crc32(data);

    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6); // UTF-8
    local.writeUInt16LE(8, 8); // deflate
    local.writeUInt16LE(time, 10);
    local.writeUInt16LE(day, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(compressed.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(name.length, 26);
    local.writeUInt16LE(0, 28);
    chunks.push(local, name, compressed);

    const header = Buffer.alloc(46);
    header.writeUInt32LE(0x02014b50, 0);
    header.writeUInt16LE(20, 4);
    header.writeUInt16LE(20, 6);
    header.writeUInt16LE(0x0800, 8);
    header.writeUInt16LE(8, 10);
    header.writeUInt16LE(time, 12);
    header.writeUInt16LE(day, 14);
    header.writeUInt32LE(crc, 16);
    header.writeUInt32LE(compressed.length, 20);
    header.writeUInt32LE(data.length, 24);
    header.writeUInt16LE(name.length, 28);
    header.writeUInt16LE(0, 30); // extra
    header.writeUInt16LE(0, 32); // comment
    header.writeUInt16LE(0, 34); // disk
    header.writeUInt16LE(0, 36); // internal attrs
    header.writeUInt32LE(0, 38); // external attrs
    header.writeUInt32LE(offset, 42);
    central.push(header, name);

    offset += local.length + name.length + compressed.length;
  }
  const centralDirectory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(0, 4);
  end.writeUInt16LE(0, 6);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(centralDirectory.length, 12);
  end.writeUInt32LE(offset, 16);
  end.writeUInt16LE(0, 20);
  return Buffer.concat([...chunks, centralDirectory, end]);
}

function zipEntryNames(zip) {
  let eocd = -1;
  for (let index = zip.length - 22; index >= 0; index -= 1) {
    if (zip.readUInt32LE(index) === 0x06054b50) {
      eocd = index;
      break;
    }
  }
  if (eocd < 0) fail('zip 缺少 EOCD');
  const count = zip.readUInt16LE(eocd + 10);
  let pointer = zip.readUInt32LE(eocd + 16);
  const names = [];
  for (let index = 0; index < count; index += 1) {
    if (zip.readUInt32LE(pointer) !== 0x02014b50) fail('zip 中央目录损坏');
    const nameLength = zip.readUInt16LE(pointer + 28);
    const extraLength = zip.readUInt16LE(pointer + 30);
    const commentLength = zip.readUInt16LE(pointer + 32);
    names.push(zip.subarray(pointer + 46, pointer + 46 + nameLength).toString('utf8'));
    pointer += 46 + nameLength + extraLength + commentLength;
  }
  return names;
}

const VERSION = readVersion();
if (EXPECTED_VERSION && EXPECTED_VERSION !== VERSION) {
  fail(`EXPECTED_VERSION=${EXPECTED_VERSION} 与 Version.swift 的 ${VERSION} 不一致`);
}
const tauriConf = JSON.parse(fs.readFileSync(path.join(ROOT, 'windows/tauri.conf.json'), 'utf8'));
if (tauriConf.version !== VERSION) {
  fail(`windows/tauri.conf.json 版本 ${tauriConf.version} 与 Version.swift 的 ${VERSION} 不一致`);
}
const cargoToml = fs.readFileSync(path.join(ROOT, 'windows/Cargo.toml'), 'utf8');
const cargoVersion = (cargoToml.match(/^version = "([^"]+)"/m) || [])[1];
if (cargoVersion !== VERSION) {
  fail(`windows/Cargo.toml 版本 ${cargoVersion} 与 Version.swift 的 ${VERSION} 不一致`);
}
if (process.platform !== 'win32' || process.arch !== 'x64') {
  fail(`Windows 便携版必须在 Windows x64 上构建（当前 ${process.platform}/${process.arch}）`);
}

run('cargo', ['build', '--release', '--locked', '--manifest-path', 'windows/Cargo.toml', '--bin', 'soul-port-cli']);
run('cargo', ['build', '--release', '--locked', '--manifest-path', 'windows/Cargo.toml', '--features', 'gui', '--bin', 'soul-port']);
run('cargo', ['build', '--release', '--locked', '--manifest-path', 'mcp/Cargo.toml']);

const binaries = [
  {
    name: 'soul-port.exe',
    source: path.join(ROOT, 'windows/target/release/soul-port.exe'),
    note: '托盘应用（无主窗口）',
  },
  {
    name: 'soul-port-cli.exe',
    source: path.join(ROOT, 'windows/target/release/soul-port-cli.exe'),
    note: '命令行 list / find / kill',
  },
  {
    name: 'soul-port-mcp.exe',
    source: path.join(ROOT, 'mcp/target/release/soul-port-mcp.exe'),
    note: 'MCP stdio 适配程序',
  },
];
for (const binary of binaries) {
  if (!fs.existsSync(binary.source)) fail(`缺少构建产物 ${binary.source}`);
}

// 暂存目录
const stage = path.join(ROOT, 'build/windows-x64');
fs.rmSync(stage, { recursive: true, force: true });
fs.mkdirSync(stage, { recursive: true });
for (const binary of binaries) {
  fs.copyFileSync(binary.source, path.join(stage, binary.name));
}
fs.copyFileSync(path.join(ROOT, 'LICENSE'), path.join(stage, 'LICENSE'));

const cli = path.join(stage, 'soul-port-cli.exe');
const versionRun = spawnSync(cli, ['--version'], { encoding: 'utf8' });
if (versionRun.status !== 0 || versionRun.stdout.trim() !== VERSION) {
  fail(`soul-port-cli.exe --version 输出 ${JSON.stringify(versionRun.stdout)} 与 Version.swift 的 ${VERSION} 不一致`);
}
const listRun = spawnSync(cli, ['list', '--json'], { encoding: 'utf8' });
if (listRun.status !== 0) fail(`soul-port-cli.exe list --json 退出码 ${listRun.status}：${listRun.stderr}`);
try {
  const report = JSON.parse(listRun.stdout);
  if (report.version !== 1 || !Array.isArray(report.ports)) fail('list --json 形状不符合 version=1');
} catch (error) {
  fail(`soul-port-cli.exe list --json 输出不是 JSON：${error.message}`);
}

const mcp = path.join(stage, 'soul-port-mcp.exe');
const mcpRun = spawnSync(mcp, ['--mcp-list'], { encoding: 'utf8' });
if (mcpRun.status !== 0) fail(`soul-port-mcp.exe --mcp-list 退出码 ${mcpRun.status}：${mcpRun.stderr}`);
const toolNames = JSON.parse(mcpRun.stdout)
  .map((tool) => tool.name)
  .sort();
const expectedTools = ['soulport_find', 'soulport_kill', 'soulport_list', 'soulport_refresh'];
if (toolNames.join(',') !== expectedTools.join(',')) {
  fail(`MCP 工具清单不符：${toolNames.join(',')}`);
}

const readme = `SoulPort ${VERSION} — Windows x64 便携版（未签名预览）
============================================================

支持：Windows 10 1903+ / Windows 11，仅 x64。不提供 ARM64、MSI、代码签名与自动更新。
运行库：需要 Microsoft Edge WebView2 Runtime（Windows 11 自带；Windows 10 通常随 Edge
已安装，缺失时请从微软官网安装：https://developer.microsoft.com/microsoft-edge/webview2/）。
包内 exe 已静态链接 C 运行库，不需要另装 VC++ Redistributable。
未签名：首次运行会被 SmartScreen 拦下，点「更多信息」→「仍要运行」。本工具不联网、不需要管理员权限。

压缩包内文件
------------
soul-port.exe        托盘应用：正常启动只显示托盘图标，左键点击弹出面板，右键菜单有
                     「打开面板 / 刷新 / 退出」。
soul-port-cli.exe    命令行：list / find / kill / --version；加 --json 给脚本读。
soul-port-mcp.exe    MCP（stdio）适配程序：由 MCP 客户端按需启动，默认调用同目录的
                     soul-port-cli.exe（可用环境变量 SOUL_APP_CLI 覆盖）。
LICENSE              GNU AGPL v3.0 only 许可证全文。
README.txt           本文件。

使用
----
1. 解压到任意目录（不需要安装）。
2. 双击 soul-port.exe：托盘出现图标，提示当前用户可见的 TCP 监听端口数。
3. 左键托盘：采样一次并弹出面板。面板里可以刷新、复制端口、用浏览器打开
   http://localhost:<端口>，或二次确认后强制结束进程。
4. 命令行（PowerShell / cmd）：
     .\\soul-port-cli.exe list --json
     .\\soul-port-cli.exe find 3000 --json
     .\\soul-port-cli.exe kill --pid 1234 --signal TERM --yes --json
   退出码：0 成功 / 2 参数错误 / 4 不在监听 / 5 守卫拒绝 / 6 同端口多 pid。
5. MCP 客户端：command 指向 soul-port-mcp.exe，args 为 ["--mcp-stdio"]；
   soul-port-mcp.exe --mcp-list 可列出四个工具（soulport_list / soulport_find /
   soulport_kill / soulport_refresh）。工具名与参数与 macOS 版一致。

验收开关（可选）
----------------
  soul-port.exe --show-panel
      启动后立即采样并显示面板，进程保持运行直到被关闭，便于截图验收。
  soul-port.exe --selftest
      显示面板，等界面完成一次采样后输出一行 JSON 并退出；界面未加载或没有采样时
      退出码非 0。
  soul-port.exe --log-file <path>
      把上述日志同时写入文件（也可设环境变量 SOUL_PORT_GUI_LOG）。release 版是
      无控制台的 GUI 子系统，直接双击时 stdout 不可见，验收请用 --log-file。

可见范围
--------
只显示当前用户 SID 的 TCP 监听进程（按进程 token 的 SID 用 EqualSid 判定，不比较用户名）。
其他用户与读不到 token 的进程不显示，只在报告 unavailable 里计数：permission 表示打不开/
读不到 token，other-user 表示读得到但属于其他用户。不请求管理员权限，不伪造行。
JSON 的 uid 字段是 SID 的稳定 32 位散列（同当前用户一致），另附 sid 字符串字段（只增字段）。
列表 / GUI 只显示当前用户 SID 的行；但 kill 守卫、--port 歧义检查与 verified 使用全系统
原始监听表（不按 SID 过滤）。

结束进程与 TERM / KILL
----------------------
Windows 没有 SIGTERM/SIGKILL。为兼容调用方，CLI/MCP 仍接受 --signal TERM|KILL，
但两者都通过 TerminateProcess 强制结束，进程来不及清理，未保存的数据会丢失。
killed=true 只表示调用成功；verified=true 才表示 1.5 秒内用原始监听表重采样确认该端口不再被
任何 pid 监听（不区分用户；其他用户/系统进程继续监听、子进程继承或重启服务都会返回 false）。
kill 前会重新采样并过守卫：拒绝 pid 0/1/4（System Idle、System 与 Windows 不使用的 pid 1）、
自身、非当前用户、非监听、pid+port 不匹配；同端口多 pid（包括其他用户/系统进程）需用 --pid，
只给 --port 时一律按 ambiguous 拒绝（error.pids 含隐藏 pid）；读不到 uid 的隐藏 pid 按
permission 拒绝。从采样到 TerminateProcess 有毫秒级 TOCTOU 窗口，期间 PID 可能被复用；
v1 接受并在此写明。

限制
----
仅 x64、未签名；Windows 10 真机、多显示器/高 DPI、其他用户会话未逐一验证；
32 位（WOW64）目标进程的 cwd 读不到（退回可执行文件父目录或未知来源）。

隐私
----
只在本地读取端口与进程信息，不发起网络请求、不上传数据、不收集遥测。只有你点「打开」时
浏览器才会访问对应的 localhost 地址；连接记录不写入磁盘。命令行的 --log-file 只用于
--show-panel/--selftest 的验收日志，默认不写任何文件。

构建与许可
----------
源码与问题反馈：https://github.com/aeeo/soul-port
从源码构建（Windows x64，需 Rust 1.92+ / MSVC Build Tools / WebView2 Runtime / Node 24）：
  node scripts/package-windows.mjs
许可：GNU AGPL v3.0 only（AGPL-3.0-only）。Copyright © 2026 aeeo。
`;
fs.writeFileSync(path.join(stage, 'README.txt'), readme, 'utf8');

// 打 zip（含顶层目录，避免解压后散落一地）
const zipName = `SoulPort-${VERSION}-windows-x64.zip`;
const entries = [
  { name: `soul-port-windows-x64/README.txt`, data: fs.readFileSync(path.join(stage, 'README.txt')) },
  { name: `soul-port-windows-x64/LICENSE`, data: fs.readFileSync(path.join(stage, 'LICENSE')) },
  ...binaries.map((binary) => ({
    name: `soul-port-windows-x64/${binary.name}`,
    data: fs.readFileSync(path.join(stage, binary.name)),
  })),
];
const zip = buildZip(entries);
const names = zipEntryNames(zip);
const expectedNames = entries.map((entry) => entry.name).sort();
if (names.slice().sort().join('|') !== expectedNames.join('|')) {
  fail(`zip 内容校验失败：${names.join(', ')}`);
}

const dist = path.join(ROOT, 'dist');
fs.mkdirSync(dist, { recursive: true });
const zipPath = path.join(dist, zipName);
fs.writeFileSync(zipPath, zip);
const checksumPath = path.join(dist, 'SHA256SUMS-windows-x64');
fs.writeFileSync(checksumPath, `${sha256(zip)}  ${zipName}\n`, 'utf8');

console.log('\n打包完成：');
console.log(`  版本：${VERSION}（Sources/SoulPortCore/Version.swift）`);
for (const binary of binaries) {
  const file = path.join(stage, binary.name);
  const bytes = fs.statSync(file).size;
  console.log(`  ${binary.name}  ${(bytes / 1024).toFixed(1)} KiB  sha256=${sha256(fs.readFileSync(file))}`);
}
console.log(`  ${path.relative(ROOT, path.join(stage, 'README.txt'))}  ${fs.statSync(path.join(stage, 'README.txt')).size} B`);
console.log(`  暂存目录：${path.relative(ROOT, stage)}`);
console.log(`  ${path.relative(ROOT, zipPath)}  ${(zip.length / 1024 / 1024).toFixed(2)} MiB  sha256=${sha256(zip)}`);
console.log(`  ${path.relative(ROOT, checksumPath)}`);
console.log(`  MCP 工具：${toolNames.join(', ')}`);
console.log('注意：未签名、仅 x64；Windows 上结束进程是强制结束。');
