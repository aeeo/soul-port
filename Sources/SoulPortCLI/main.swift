import Darwin
import Foundation
import SoulPortCore

func fail(_ message: String, code: Int32 = 1) -> Never {
    FileHandle.standardError.write(Data("[soul-port-cli] \(message)\n".utf8))
    exit(code)
}

func printJSON<T: Encodable>(_ value: T) {
    do {
        print(try Reports.text(value))
    } catch {
        fail("JSON 编码失败：\(error.localizedDescription)")
    }
}

func usage() -> Never {
    let text = """
    用法：
      soul-port-cli list [--json]
      soul-port-cli find <port> [--json]
      soul-port-cli kill (--pid <pid> | --port <port> | --pid <pid> --port <port>)
                       [--signal TERM|KILL] --yes [--json]
      soul-port-cli --dump-fixtures <dir> [--pid <pid>]
      soul-port-cli --version

    退出码：0 成功 / 2 参数错误 / 4 不在监听 / 5 守卫拒绝 / 6 同端口多 pid
    端口来源只有 libproc；root 与其他用户的监听端口不可见，不伪造行。
    """
    FileHandle.standardError.write(Data((text + "\n").utf8))
    exit(2)
}

func humanList(_ report: ListReport) {
    if report.ports.isEmpty {
        print("没有可见的监听端口")
        return
    }
    for group in report.groups {
        print(group.label)
        for port in group.ports {
            for record in report.ports where record.port == port && (record.groupKey ?? Grouping.key(cwd: record.cwd, executable: record.executable)) == group.key {
                let pid = record.pid.map(String.init) ?? "-"
                let process = record.process ?? "?"
                let command = record.commandLine ?? record.executable ?? ""
                print("  \(port)\t\(process)\t\(pid)\t\(command)")
            }
        }
    }
    if !report.unavailable.isEmpty {
        let total = report.unavailable.map(\.count).reduce(0, +)
        print("（另有 \(total) 个进程的 fd 表不可读：权限或已退出）")
    }
}

func humanFind(_ report: FindReport) {
    for record in report.matches {
        let pid = record.pid.map(String.init) ?? "-"
        print("\(record.port)\t\(record.family)\t\(record.address)\t\(record.process ?? "?")\t\(pid)\t\(record.cwd ?? "-")")
    }
}

func errorCode(for reason: KillDenyReason) -> String {
    switch reason {
    case .ambiguous: return "ambiguous"
    case .notListening: return "not-listening"
    case .needsConfirm, .unsupportedSignal: return "bad-request"
    case .pid1, .selfProcess, .permission, .mismatch: return "forbidden"
    }
}

func emitKillError(_ detail: ErrorDetail, reason: KillDenyReason, json: Bool) -> Never {
    if json {
        printJSON(ErrorReport(error: detail))
    } else {
        FileHandle.standardError.write(Data("[soul-port-cli] 拒绝终止：\(detail.reason)\n".utf8))
    }
    exit(reason.exitCode)
}

var arguments = Array(CommandLine.arguments.dropFirst())
let json = arguments.contains("--json")
arguments.removeAll { $0 == "--json" }

guard let command = arguments.first else { usage() }

switch command {
case "--version":
    print(AppVersion.value)

case "list":
    let sample = PortSampler.sample()
    if let error = sample.error {
        if json {
            printJSON(ErrorReport(error: ErrorDetail(code: "sample-failed", reason: error)))
            exit(1)
        }
        fail(error)
    }
    let report = Reports.list(sample)
    if json { printJSON(report) } else { humanList(report) }

case "find":
    guard arguments.count >= 2, let port = UInt16(arguments[1]) else {
        fail("find 需要一个端口号：soul-port-cli find 3000", code: 2)
    }
    let sample = PortSampler.sample()
    if let error = sample.error {
        if json {
            printJSON(ErrorReport(error: ErrorDetail(code: "sample-failed", reason: error)))
            exit(1)
        }
        fail(error)
    }
    let report = Reports.find(port: port, sample: sample)
    if json { printJSON(report) } else { humanFind(report) }
    if report.matches.isEmpty { exit(4) }

case "kill":
    var pid: Int32?
    var port: UInt16?
    var signalText = "TERM"
    var confirmed = false
    var index = 1
    while index < arguments.count {
        switch arguments[index] {
        case "--pid":
            guard index + 1 < arguments.count, let value = Int32(arguments[index + 1]) else {
                fail("--pid 需要一个整数", code: 2)
            }
            pid = value
            index += 2
        case "--port":
            guard index + 1 < arguments.count, let value = UInt16(arguments[index + 1]) else {
                fail("--port 需要一个整数", code: 2)
            }
            port = value
            index += 2
        case "--signal":
            guard index + 1 < arguments.count else { fail("--signal 需要 TERM 或 KILL", code: 2) }
            signalText = arguments[index + 1]
            index += 2
        case "--yes":
            confirmed = true
            index += 1
        default:
            fail("未知参数 \(arguments[index])", code: 2)
        }
    }
    guard pid != nil || port != nil else {
        fail("kill 需要 --pid 或 --port", code: 2)
    }
    let signal = KillSignal(raw: signalText)
    let target = KillTarget(pid: pid, port: port, signal: signal, confirmed: confirmed)
    let outcome = KillRunner.execute(target: target)
    if let samplingError = outcome.samplingError {
        let detail = ErrorDetail(
            code: "sample-failed",
            reason: samplingError,
            pid: pid,
            port: port,
            pids: nil
        )
        if json { printJSON(ErrorReport(error: detail)) }
        fail(samplingError, code: 1)
    }

    switch outcome.decision {
    case .deny(let reason):
        var pids: [Int32]?
        if reason == .ambiguous, let port {
            let sample = PortSampler.sample()
            pids = Array(Set(sample.records.filter { $0.port == port }.compactMap(\.pid))).sorted()
        }
        let detail = ErrorDetail(
            code: errorCode(for: reason),
            reason: reason.rawValue,
            pid: pid,
            port: port,
            pids: pids
        )
        emitKillError(detail, reason: reason, json: json)
    case .allow(let allowedPid, let allowedPort):
        if !outcome.killed {
            let detail = ErrorDetail(
                code: "kill-failed",
                reason: outcome.message ?? "signal-not-sent",
                pid: allowedPid,
                port: allowedPort,
                pids: nil
            )
            if json { printJSON(ErrorReport(error: detail)) }
            fail(outcome.message ?? "信号发送失败", code: 1)
        }
        let report = KillReport(
            killed: true,
            pid: allowedPid,
            port: allowedPort,
            signal: (signal ?? .term).rawValue,
            verified: outcome.verified,
            at: Reports.iso8601()
        )
        if json {
            printJSON(report)
        } else {
            print("sent \((signal ?? .term).rawValue) to pid \(allowedPid) (port \(allowedPort)), verified=\(outcome.verified)")
        }
    }

case "--dump-fixtures":
    guard arguments.count >= 2 else { fail("--dump-fixtures 需要一个目录", code: 2) }
    let directory = URL(fileURLWithPath: arguments[1], isDirectory: true)
    var pid: Int32?
    if let flag = arguments.firstIndex(of: "--pid"), flag + 1 < arguments.count {
        guard let value = Int32(arguments[flag + 1]) else { fail("--pid 需要一个整数", code: 2) }
        pid = value
    }
    do {
        let expected = try FixtureDumper.dump(to: directory, pid: pid)
        printJSON(expected)
    } catch {
        fail(error.localizedDescription)
    }

default:
    usage()
}