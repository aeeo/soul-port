import Darwin
import Foundation
import SoulPortSys

public struct Unavailable: Codable, Sendable, Equatable {
    public let scope: String
    public let count: Int
    public let reason: String

    public init(scope: String, count: Int, reason: String) {
        self.scope = scope
        self.count = count
        self.reason = reason
    }
}

public struct SampleResult: Sendable {
    public let records: [PortRecord]
    public let unreadablePids: Int
    public let elapsedMs: Int
    public let error: String?

    public init(records: [PortRecord], unreadablePids: Int, elapsedMs: Int, error: String?) {
        self.records = records
        self.unreadablePids = unreadablePids
        self.elapsedMs = elapsedMs
        self.error = error
    }
}

public enum PortSampler {
    public static let home = FileManager.default.homeDirectoryForCurrentUser.path
    public static let userName = NSUserName()

    /// 全机采样一次。只读 libproc；读不到的 pid 只计入聚合数，不伪造行。
    public static func sample(selfPid: Int32 = getpid(), callerUID: UInt32 = getuid()) -> SampleResult {
        let started = DispatchTime.now().uptimeNanoseconds
        let capacity = 4096
        var buffer = [soul_listener](repeating: soul_listener(), count: capacity)
        var unreadable: Int32 = 0
        let count = buffer.withUnsafeMutableBufferPointer { pointer -> Int32 in
            guard let base = pointer.baseAddress else { return -1 }
            return soul_port_scan_listeners(base, Int32(capacity), &unreadable)
        }

        if count < 0 {
            let elapsed = Int((DispatchTime.now().uptimeNanoseconds - started) / 1_000_000)
            return SampleResult(
                records: [],
                unreadablePids: 0,
                elapsedMs: elapsed,
                error: "读取监听端口失败（errno \(count)）"
            )
        }

        let total = min(Int(count), capacity)
        var records: [PortRecord] = []
        // 只把「同 pid 同端口的 v4 + v6」合成一条；同 family 的另一条绑定保留成独立行。
        var pairIndex: [String: Int] = [:]
        var seenExact = Set<String>()
        var metadata: [Int32: Meta] = [:]

        for index in 0..<total {
            let item = buffer[index]
            let pid = item.pid
            guard pid > 0 else { continue }
            let key = "\(pid):\(item.port)"
            let address = addressString(item)
            let family = item.family == 4 ? "ipv4" : "ipv6"
            let exact = "\(pid):\(item.port):\(family):\(address)"
            if seenExact.contains(exact) { continue }

            if let existingIndex = pairIndex[key], records[existingIndex].family != family {
                let existing = records[existingIndex]
                let preferNew = existing.family == "ipv6" && family == "ipv4"
                records[existingIndex] = PortRecord(
                    port: existing.port,
                    proto: existing.proto,
                    family: preferNew ? family : existing.family,
                    address: preferNew ? address : existing.address,
                    alsoIPv6: true,
                    pid: existing.pid,
                    process: existing.process,
                    executable: existing.executable,
                    cwd: existing.cwd,
                    commandLine: existing.commandLine,
                    uid: existing.uid,
                    canKill: existing.canKill,
                    reason: existing.reason,
                    groupKey: existing.groupKey
                )
                seenExact.insert(exact)
                continue
            }

            let meta = metadata[pid] ?? loadMeta(pid: pid)
            metadata[pid] = meta
            let reason = KillGuard.derivedReason(
                pid: pid,
                uid: UInt32(item.uid),
                selfPid: selfPid,
                callerUID: callerUID
            )
            let groupKey = Grouping.key(cwd: meta.cwd, executable: meta.executable)
            let record = PortRecord(
                port: item.port,
                family: family,
                address: address,
                alsoIPv6: false,
                pid: pid,
                process: meta.name,
                executable: meta.executable,
                cwd: meta.cwd,
                commandLine: meta.commandLine,
                uid: UInt32(item.uid),
                canKill: reason == nil,
                reason: reason?.rawValue,
                groupKey: groupKey
            )
            records.append(record)
            seenExact.insert(exact)
            if pairIndex[key] == nil { pairIndex[key] = records.count - 1 }
        }

        records.sort { lhs, rhs in
            if lhs.port != rhs.port { return lhs.port < rhs.port }
            if (lhs.pid ?? 0) != (rhs.pid ?? 0) { return (lhs.pid ?? 0) < (rhs.pid ?? 0) }
            if lhs.family != rhs.family { return lhs.family < rhs.family }
            return lhs.address < rhs.address
        }

        let elapsed = Int((DispatchTime.now().uptimeNanoseconds - started) / 1_000_000)
        return SampleResult(
            records: records,
            unreadablePids: Int(unreadable),
            elapsedMs: elapsed,
            error: nil
        )
    }

    /// 只读探测 pid 的 owner uid；用于 root/他人端口不在采样集合时的拒绝判定。
    public static func uid(for pid: Int32) -> UInt32? {
        var uid: uid_t = 0
        if soul_port_pid_uid(pid, &uid) == 0 { return UInt32(uid) }
        return nil
    }

    private struct Meta {
        var name: String?
        var executable: String?
        var cwd: String?
        var commandLine: String?
    }

    private static func loadMeta(pid: Int32) -> Meta {
        var meta = Meta()
        var nameBuffer = [CChar](repeating: 0, count: 1024)
        if soul_port_pid_name(pid, &nameBuffer, nameBuffer.count) == 0 {
            meta.name = String(cString: nameBuffer)
        }
        var pathBuffer = [CChar](repeating: 0, count: 4096)
        if soul_port_pid_path(pid, &pathBuffer, pathBuffer.count) == 0 {
            meta.executable = String(cString: pathBuffer)
        }
        var cwdBuffer = [CChar](repeating: 0, count: 4096)
        if soul_port_pid_cwd(pid, &cwdBuffer, cwdBuffer.count) == 0 {
            meta.cwd = String(cString: cwdBuffer)
        }
        var argsBuffer = [CChar](repeating: 0, count: 8192)
        if soul_port_pid_args(pid, &argsBuffer, argsBuffer.count) > 0 {
            meta.commandLine = PortRecord.truncateCommandLine(String(cString: argsBuffer))
        }
        return meta
    }

    private static func addressString(_ listener: soul_listener) -> String {
        var copy = listener
        return withUnsafeBytes(of: copy.address) { raw in
            guard let base = raw.bindMemory(to: CChar.self).baseAddress else { return "" }
            return String(cString: base)
        }
    }
}