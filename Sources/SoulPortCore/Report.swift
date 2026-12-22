import Darwin
import Foundation

public struct HostInfo: Codable, Sendable, Equatable {
    public let user: String
    public let uid: UInt32

    public init(user: String, uid: UInt32) {
        self.user = user
        self.uid = uid
    }
}

/// `list --json` / `refresh --json` 的完整报告。
public struct ListReport: Codable, Sendable {
    public let version: Int
    public let generatedAt: String
    public let sampledMs: Int
    public let host: HostInfo
    public let ports: [PortRecord]
    public let groups: [PortGroup]
    public let unavailable: [Unavailable]

    public init(
        version: Int = 1,
        generatedAt: String,
        sampledMs: Int,
        host: HostInfo,
        ports: [PortRecord],
        groups: [PortGroup],
        unavailable: [Unavailable]
    ) {
        self.version = version
        self.generatedAt = generatedAt
        self.sampledMs = sampledMs
        self.host = host
        self.ports = ports
        self.groups = groups
        self.unavailable = unavailable
    }
}

public struct FindReport: Codable, Sendable {
    public let version: Int
    public let port: UInt16
    public let matches: [PortRecord]

    public init(version: Int = 1, port: UInt16, matches: [PortRecord]) {
        self.version = version
        self.port = port
        self.matches = matches
    }
}

public struct KillReport: Codable, Sendable {
    public let version: Int
    public let killed: Bool
    public let pid: Int32
    public let port: UInt16
    public let signal: String
    public let verified: Bool
    public let at: String

    public init(
        version: Int = 1,
        killed: Bool,
        pid: Int32,
        port: UInt16,
        signal: String,
        verified: Bool,
        at: String
    ) {
        self.version = version
        self.killed = killed
        self.pid = pid
        self.port = port
        self.signal = signal
        self.verified = verified
        self.at = at
    }
}

public struct ErrorDetail: Codable, Sendable, Equatable {
    public let code: String
    public let reason: String
    public let pid: Int32?
    public let port: UInt16?
    public let pids: [Int32]?

    public init(code: String, reason: String, pid: Int32? = nil, port: UInt16? = nil, pids: [Int32]? = nil) {
        self.code = code
        self.reason = reason
        self.pid = pid
        self.port = port
        self.pids = pids
    }

    /// 可选字段显式输出 null，方便机器读；不省略键。
    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(code, forKey: .code)
        try container.encode(reason, forKey: .reason)
        try container.encode(pid, forKey: .pid)
        try container.encode(port, forKey: .port)
        try container.encode(pids, forKey: .pids)
    }
}

public struct ErrorReport: Codable, Sendable, Equatable {
    public let version: Int
    public let error: ErrorDetail

    public init(version: Int = 1, error: ErrorDetail) {
        self.version = version
        self.error = error
    }
}

public enum Reports {
    public static func iso8601(_ date: Date = Date()) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        return formatter.string(from: date)
    }

    public static func host() -> HostInfo {
        HostInfo(user: PortSampler.userName, uid: UInt32(getuid()))
    }

    public static func list(_ sample: SampleResult, now: Date = Date()) -> ListReport {
        var unavailable: [Unavailable] = []
        if sample.unreadablePids > 0 {
            unavailable.append(Unavailable(scope: "pid", count: sample.unreadablePids, reason: "permission"))
        }
        return ListReport(
            generatedAt: iso8601(now),
            sampledMs: sample.elapsedMs,
            host: host(),
            ports: sample.records,
            groups: Grouping.groups(from: sample.records, home: PortSampler.home),
            unavailable: unavailable
        )
    }

    public static func find(port: UInt16, sample: SampleResult) -> FindReport {
        FindReport(port: port, matches: sample.records.filter { $0.port == port })
    }

    public static func encode<T: Encodable>(_ value: T) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(value)
    }

    public static func text<T: Encodable>(_ value: T) throws -> String {
        String(decoding: try encode(value), as: UTF8.self)
    }
}