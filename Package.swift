// swift-tools-version: 6.0
// soul-port：菜单栏端口查看与受控终止。
//
// 五个 target：
// - SoulPortSys：项目内 C shim，解 libproc 的 socket_fdinfo / fdlist / KERN_PROCARGS2。
//   这些结构里有 C union，Swift 无法直接表达；C 是仓库内源码，不是第三方依赖。
// - SoulPortCore：纯逻辑 + 采样编排，GUI 与 CLI 共用，可单测。
// - SoulPortApp：菜单栏 App（无 Dock 图标，LSUIElement）。
// - SoulPortCLI：list / find / kill / --dump-fixtures，也是 MCP 适配程序的唯一业务入口。
// - SoulPortCoreTests：守卫矩阵、分组、缓冲区解码、报告形状。
import PackageDescription

let package = Package(
    name: "soul-port",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "soul-port", targets: ["SoulPortApp"]),
        .executable(name: "soul-port-cli", targets: ["SoulPortCLI"]),
        .library(name: "SoulPortCore", targets: ["SoulPortCore"]),
    ],
    targets: [
        .target(
            name: "SoulPortSys",
            path: "Sources/SoulPortSys"
        ),
        .target(
            name: "SoulPortCore",
            dependencies: ["SoulPortSys"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .executableTarget(
            name: "SoulPortApp",
            dependencies: ["SoulPortCore"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .executableTarget(
            name: "SoulPortCLI",
            dependencies: ["SoulPortCore"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        .testTarget(
            name: "SoulPortCoreTests",
            dependencies: ["SoulPortCore", "SoulPortSys"],
            path: "Tests/SoulPortCoreTests",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)