import AppKit
import Foundation
import SoulPortCore
import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem?
    private var popover: NSPopover?
    private let model = PanelModel()
    private let selftest: Bool

    init(selftest: Bool) {
        self.selftest = selftest
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let image = Bundle.main.image(forResource: "StatusTemplate") {
            image.isTemplate = true
            image.size = NSSize(width: 18, height: 18)
            item.button?.image = image
            item.button?.imagePosition = .imageLeading
        }
        item.button?.target = self
        item.button?.action = #selector(togglePopover)
        item.button?.font = NSFont.systemFont(ofSize: 12, weight: .medium)
        statusItem = item
        refreshTitle()

        if selftest {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
                self?.runSelfTest()
            }
        }
    }

    /// 采样一次再更新标题：没有定时器，不常驻轮询。
    private func refreshTitle() {
        model.refresh()
        guard let button = statusItem?.button else { return }
        let prefix = button.image == nil ? "⇄ " : " "
        if let report = model.report {
            button.title = prefix + "\(report.ports.count)"
            button.toolTip = "SoulPort：\(report.ports.count) 个可见监听端口"
        } else {
            button.title = prefix + "!"
            button.toolTip = model.error ?? "采样失败"
        }
    }

    @objc private func togglePopover() {
        guard let button = statusItem?.button else { return }
        model.refresh()
        if popover == nil {
            let popover = NSPopover()
            popover.behavior = .transient
            popover.animates = false
            popover.contentSize = NSSize(width: 460, height: 540)
            popover.contentViewController = NSHostingController(rootView: ContentView(model: model))
            self.popover = popover
        }
        if popover?.isShown == true {
            popover?.performClose(nil)
        } else {
            // 状态项点击是用户显式动作；激活 App 才能让面板里的按钮一次点中。
            NSApp.activate(ignoringOtherApps: true)
            popover?.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        }
    }

    private func runSelfTest() {
        togglePopover()
        let report = model.report
        let payload: [String: Any] = [
            "statusItem": statusItem != nil,
            "panel": popover?.isShown ?? false,
            "listeners": report?.ports.count ?? 0,
            "groups": report?.groups.count ?? 0,
            "title": statusItem?.button?.title ?? "",
        ]
        if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]),
           let text = String(data: data, encoding: .utf8) {
            print(text)
        }
        NSApp.terminate(nil)
    }
}