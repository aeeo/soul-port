import Foundation

public enum KillSignal: String, Codable, Sendable, CaseIterable {
    case term = "TERM"
    case kill = "KILL"

    public var number: Int32 {
        switch self {
        case .term: return 15
        case .kill: return 9
        }
    }

    public init?(raw: String) {
        switch raw.uppercased() {
        case "TERM": self = .term
        case "KILL": self = .kill
        default: return nil
        }
    }
}

public struct KillTarget: Sendable, Equatable {
    public var pid: Int32?
    public var port: UInt16?
    /// nil 表示用户给了不支持的信号；Matrix 第 1 条据此拒绝。
    public var signal: KillSignal?
    public var confirmed: Bool

    public init(pid: Int32? = nil, port: UInt16? = nil, signal: KillSignal?, confirmed: Bool) {
        self.pid = pid
        self.port = port
        self.signal = signal
        self.confirmed = confirmed
    }
}

public struct KillContext: Sendable, Equatable {
    public var selfPid: Int32
    public var callerUID: UInt32
    public var records: [PortRecord]
    /// pid 不在 records 里时，用一次只读取回的 uid；root 端口不可见时仍能拒绝。
    public var resolvedUID: UInt32?

    public init(selfPid: Int32, callerUID: UInt32, records: [PortRecord], resolvedUID: UInt32? = nil) {
        self.selfPid = selfPid
        self.callerUID = callerUID
        self.records = records
        self.resolvedUID = resolvedUID
    }
}

public enum KillDenyReason: String, Codable, Sendable, CaseIterable {
    case needsConfirm
    case pid1
    case selfProcess
    case permission
    case notListening
    case ambiguous
    case mismatch
    case unsupportedSignal

    /// CLI 退出码：参数 2；不在监听 4；守卫 5；歧义 6。
    public var exitCode: Int32 {
        switch self {
        case .needsConfirm, .unsupportedSignal: return 2
        case .notListening: return 4
        case .pid1, .selfProcess, .permission, .mismatch: return 5
        case .ambiguous: return 6
        }
    }
}

public enum KillDecision: Equatable, Sendable {
    case allow(pid: Int32, port: UInt16)
    case deny(KillDenyReason)

    public var isAllowed: Bool {
        if case .allow = self { return true }
        return false
    }
}

public enum KillGuard {
    /// 采样时派生 canKill / reason，UI 不重算。
    public static func derivedReason(
        pid: Int32?,
        uid: UInt32,
        selfPid: Int32,
        callerUID: UInt32
    ) -> KillDenyReason? {
        if pid == 1 { return .pid1 }
        if pid == selfPid { return .selfProcess }
        if uid != callerUID { return .permission }
        return nil
    }

    /// 纯函数，无 I/O；判定矩阵自上而下，第一条命中即返回。
    public static func decide(_ target: KillTarget, _ context: KillContext) -> KillDecision {
        // 1. 信号不在 TERM / KILL
        guard target.signal != nil else { return .deny(.unsupportedSignal) }
        // 2. 未二次确认
        guard target.confirmed else { return .deny(.needsConfirm) }
        // 3. pid 1
        // 4. 自身
        if let pid = target.pid {
            if pid == 1 { return .deny(.pid1) }
            if pid == context.selfPid { return .deny(.selfProcess) }
        }
        // 5. uid：有 pid 时用采样记录或只读探测到的 uid；只给 port 时看全部命中行。
        if let pid = target.pid {
            let recordUID = context.records.first(where: { $0.pid == pid })?.uid
            if let uid = context.resolvedUID ?? recordUID, uid != context.callerUID {
                return .deny(.permission)
            }
        } else {
            let matching = context.records.filter { $0.port == target.port }
            if matching.contains(where: { $0.uid != context.callerUID }) {
                return .deny(.permission)
            }
        }

        if let pid = target.pid, let port = target.port {
            // 9. pid + port 必须指向同一条记录
            guard let hit = context.records.first(where: { $0.pid == pid && $0.port == port }) else {
                return .deny(.mismatch)
            }
            return .allow(pid: hit.pid ?? pid, port: hit.port)
        }

        if let pid = target.pid {
            // 8. 只给 pid：必须在当前监听集合里
            guard let hit = context.records.first(where: { $0.pid == pid }) else {
                return .deny(.notListening)
            }
            return .allow(pid: hit.pid ?? pid, port: hit.port)
        }

        guard let port = target.port else { return .deny(.notListening) }
        let matching = context.records.filter { $0.port == port }
        // 6. 只给 port：0 条
        if matching.isEmpty { return .deny(.notListening) }
        let pids = Set(matching.compactMap(\.pid))
        // 7. 只给 port：多 pid 一律拒绝，要求用 pid
        if pids.count >= 2 { return .deny(.ambiguous) }
        guard let pid = pids.first else { return .deny(.notListening) }
        // 只给 port 时解析出的 pid 也必须过 pid 1 / 自身检查。
        if pid == 1 { return .deny(.pid1) }
        if pid == context.selfPid { return .deny(.selfProcess) }
        // 10. 其余允许
        return .allow(pid: pid, port: port)
    }
}