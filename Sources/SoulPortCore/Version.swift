import Foundation

/// 版本号唯一事实源。Info.plist 与 CLI/MCP 报告都从同一个生成值来，不在包内手改。
public enum AppVersion {
    public static let value = "0.1.0"
}

/// bundle identifier；状态目录与 MCP 报告共用。
public enum AppIdentity {
    public static let bundleID = "space.soul.port"
    public static let shape = "swift"
}