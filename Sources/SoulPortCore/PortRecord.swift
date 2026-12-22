import Foundation

/// 一条监听记录。`list --json` 的 `ports[]` 元素。
///
/// 字段只增不改；`canKill` / `reason` 在采样时由 KillGuard 算好，UI 不重算。
public struct PortRecord: Codable, Sendable, Equatable, Identifiable {
    public let port: UInt16
    public let proto: String
    public let family: String
    public let address: String
    public let alsoIPv6: Bool
    public let pid: Int32?
    public let process: String?
    public let executable: String?
    public let cwd: String?
    public let commandLine: String?
    public let uid: UInt32
    public let canKill: Bool
    public let reason: String?
    public let groupKey: String?

    public var id: String { "\(pid.map(String.init) ?? "-"):\(port):\(family):\(address)" }

    enum CodingKeys: String, CodingKey {
        case port
        case proto = "protocol"
        case family
        case address
        case alsoIPv6
        case pid
        case process
        case executable
        case cwd
        case commandLine
        case uid
        case canKill
        case reason
        case groupKey
    }

    public init(
        port: UInt16,
        proto: String = "tcp",
        family: String,
        address: String,
        alsoIPv6: Bool = false,
        pid: Int32?,
        process: String?,
        executable: String?,
        cwd: String?,
        commandLine: String?,
        uid: UInt32,
        canKill: Bool,
        reason: String?,
        groupKey: String? = nil
    ) {
        self.port = port
        self.proto = proto
        self.family = family
        self.address = address
        self.alsoIPv6 = alsoIPv6
        self.pid = pid
        self.process = process
        self.executable = executable
        self.cwd = cwd
        self.commandLine = commandLine
        self.uid = uid
        self.canKill = canKill
        self.reason = reason
        self.groupKey = groupKey
    }

    /// 可选字段显式输出 null，不省略键；机器可读优先。
    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(port, forKey: .port)
        try container.encode(proto, forKey: .proto)
        try container.encode(family, forKey: .family)
        try container.encode(address, forKey: .address)
        try container.encode(alsoIPv6, forKey: .alsoIPv6)
        try container.encode(pid, forKey: .pid)
        try container.encode(process, forKey: .process)
        try container.encode(executable, forKey: .executable)
        try container.encode(cwd, forKey: .cwd)
        try container.encode(commandLine, forKey: .commandLine)
        try container.encode(uid, forKey: .uid)
        try container.encode(canKill, forKey: .canKill)
        try container.encode(reason, forKey: .reason)
        try container.encode(groupKey, forKey: .groupKey)
    }

    /// 命令行超过 512 字符截断并加省略号；机器字段不做二次加工。
    public static func truncateCommandLine(_ value: String) -> String {
        guard value.count > 512 else { return value }
        return String(value.prefix(511)) + "…"
    }
}