import AppKit
import Foundation
import SoulPortCore
import SwiftUI

@MainActor
final class PanelModel: ObservableObject {
    @Published var report: ListReport?
    @Published var error: String?
    @Published var notice: String?
    let allowsActions: Bool

    init(report: ListReport? = nil, allowsActions: Bool = true) {
        self.report = report
        self.allowsActions = allowsActions
    }

    func refresh() {
        let sample = PortSampler.sample()
        if let message = sample.error {
            error = message
            report = nil
        } else {
            report = Reports.list(sample)
            error = nil
        }
    }

    func copy(port: UInt16) {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(String(port), forType: .string)
        notice = "已复制 \(port)"
    }

    func open(port: UInt16) {
        guard let url = URL(string: "http://localhost:\(port)") else { return }
        NSWorkspace.shared.open(url)
    }

    func terminate(_ record: PortRecord, signal: KillSignal) {
        guard allowsActions, let pid = record.pid else { return }
        let alert = NSAlert()
        alert.messageText = "向 \(record.process ?? "pid \(pid)") 发送 \(signal.rawValue)？"
        alert.informativeText = "端口 \(record.port)，pid \(pid)。TERM 允许进程清理；KILL 立即终止。"
        alert.alertStyle = .warning
        alert.addButton(withTitle: "发送 \(signal.rawValue)")
        alert.addButton(withTitle: "取消")
        guard alert.runModal() == .alertFirstButtonReturn else { return }

        let outcome = KillRunner.execute(
            target: KillTarget(pid: pid, port: record.port, signal: signal, confirmed: true)
        )
        refresh()
        switch outcome.decision {
        case .deny(let reason):
            error = "已拒绝：\(reason.rawValue)"
        case .allow:
            if outcome.killed {
                notice = outcome.verified
                    ? "已发送 \(signal.rawValue)，端口已消失"
                    : "已发送 \(signal.rawValue)，1.5s 内端口仍在"
            } else {
                error = outcome.message ?? "信号发送失败"
            }
        }
    }
}

extension KillDenyReason {
    var label: String {
        switch self {
        case .pid1: return "pid 1 不可终止"
        case .selfProcess: return "自身进程，不可终止"
        case .permission: return "他人 / root 进程，只读"
        case .notListening: return "已不在监听"
        case .needsConfirm: return "需要二次确认"
        case .ambiguous: return "同端口多 pid，请按 pid 终止"
        case .mismatch: return "pid 与端口不匹配"
        case .unsupportedSignal: return "不支持的信号"
        }
    }
}