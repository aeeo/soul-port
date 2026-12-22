import SwiftUI
import SoulPortCore

/// 一行端口：端口 / 进程 / pid / cwd / 命令行 + 四个动作。
struct PanelRow: View {
    let record: PortRecord
    let onCopy: () -> Void
    let onOpen: () -> Void
    let onSignal: (KillSignal) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text("\(record.port)")
                        .font(.system(size: 14, weight: .semibold, design: .monospaced))
                    Text(record.process ?? "?")
                        .font(.system(size: 11, weight: .medium))
                    Text("pid \(record.pid.map(String.init) ?? "-")")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)
                    if record.alsoIPv6 {
                        Text("v4+v6")
                            .font(.system(size: 8, weight: .medium))
                            .foregroundStyle(.tertiary)
                    }
                }
                Text(record.cwd ?? record.executable ?? "-")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if let command = record.commandLine {
                    Text(command)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.tertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                if let reason = record.reason, let deny = KillDenyReason(rawValue: reason) {
                    Text(deny.label)
                        .font(.system(size: 10))
                        .foregroundStyle(.orange)
                }
            }
            Spacer(minLength: 2)
            VStack(alignment: .trailing, spacing: 4) {
                HStack(spacing: 4) {
                    Button("复制", action: onCopy)
                    Button("打开", action: onOpen)
                }
                HStack(spacing: 4) {
                    Button("TERM") { onSignal(.term) }
                    Button("KILL") { onSignal(.kill) }
                }
                .disabled(!record.canKill || record.pid == nil)
            }
            .buttonStyle(.bordered)
            .controlSize(.mini)
        }
        .padding(8)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(Color(nsColor: .separatorColor).opacity(0.5), lineWidth: 0.5)
        )
    }
}