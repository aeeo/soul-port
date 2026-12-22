import AppKit
import SoulPortCore

// 菜单栏 App：无 Dock 图标（Info.plist LSUIElement + .accessory）。
// 在创建 NSApplication 之前分流离屏快照；--selftest 走正常启动，交给 AppDelegate 打印证据。
// 顶层代码在主线程执行，用 assumeIsolated 把 @MainActor 的 AppKit 调用收进来。
let arguments = Array(CommandLine.arguments.dropFirst())

if arguments.first == "--snapshot" {
    let path = arguments.count > 1 ? arguments[1] : "build/port-panel.png"
    MainActor.assumeIsolated {
        Snapshot.render(to: path)
    }
    exit(0)
}

MainActor.assumeIsolated {
    let application = NSApplication.shared
    let delegate = AppDelegate(selftest: arguments.contains("--selftest"))
    application.delegate = delegate
    application.setActivationPolicy(.accessory)
    application.run()
}