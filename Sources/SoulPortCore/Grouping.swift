import Foundation

/// 一个 cwd 分组。`groups[]` 只带端口号，明细仍在 `ports[]`。
public struct PortGroup: Codable, Sendable, Equatable {
    public let key: String
    public let label: String
    public let ports: [UInt16]

    public init(key: String, label: String, ports: [UInt16]) {
        self.key = key
        self.label = label
        self.ports = ports
    }
}

public enum Grouping {
    public static let unknownKey = "unknown"
    public static let unknownLabel = "未知来源"

    /// cwd 优先；cwd 是 `/` 或空时退到可执行文件父目录；都没有则 unknown。
    public static func key(cwd: String?, executable: String?) -> String {
        if let cwd, !cwd.isEmpty, cwd != "/" {
            return cwd
        }
        if let executable, !executable.isEmpty, executable.hasPrefix("/") {
            let parent = (executable as NSString).deletingLastPathComponent
            if !parent.isEmpty, parent != "/" {
                return parent
            }
        }
        return unknownKey
    }

    /// 家目录内缩成 `~/…`；家目录外保持绝对路径；unknown 用固定标签。
    public static func label(for key: String, home: String) -> String {
        if key == unknownKey { return unknownLabel }
        let normalizedHome = home.hasSuffix("/") ? String(home.dropLast()) : home
        if !normalizedHome.isEmpty, key == normalizedHome { return "~" }
        if !normalizedHome.isEmpty, key.hasPrefix(normalizedHome + "/") {
            return "~" + key.dropFirst(normalizedHome.count)
        }
        return key
    }

    /// 组内端口升序；组间按端口数降序、再按 key 升序；unknown 永远最后。
    public static func groups(from records: [PortRecord], home: String) -> [PortGroup] {
        var buckets: [String: Set<UInt16>] = [:]
        for record in records {
            let key = record.groupKey ?? Grouping.key(cwd: record.cwd, executable: record.executable)
            buckets[key, default: []].insert(record.port)
        }
        let groups = buckets.map { key, ports in
            PortGroup(key: key, label: label(for: key, home: home), ports: ports.sorted())
        }
        return groups.sorted { lhs, rhs in
            if lhs.key == unknownKey { return false }
            if rhs.key == unknownKey { return true }
            if lhs.ports.count != rhs.ports.count { return lhs.ports.count > rhs.ports.count }
            return lhs.key < rhs.key
        }
    }
}