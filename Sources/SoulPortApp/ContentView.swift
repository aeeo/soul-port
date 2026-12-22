import SwiftUI
import SoulPortCore

/// 菜单栏面板根视图。分组、行、动作全在这里；采样与守卫在 Core。
struct ContentView: View {
    @ObservedObject var model: PanelModel

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            header

            if let error = model.error {
                Text(error)
                    .font(.system(size: 11))
                    .foregroundStyle(.red)
            }

            if let notice = model.notice {
                Text(notice)
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
            }

            Divider()

            if let report = model.report, !report.ports.isEmpty {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(report.groups, id: \.key) { group in
                            groupSection(group, report: report)
                        }
                    }
                    .padding(.bottom, 6)
                }
            } else if model.error == nil {
                emptyState
            }

            footer
        }
        .padding(14)
        .frame(width: 460, height: 540)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "arrow.left.arrow.right.circle")
                .foregroundStyle(.tint)
            Text("SoulPort")
                .font(.system(size: 15, weight: .semibold))
            Spacer()
            if let report = model.report {
                Text("\(report.ports.count) 个监听")
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                Text("\(report.sampledMs)ms")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(.tertiary)
            }
            Button {
                model.refresh()
            } label: {
                Image(systemName: "arrow.clockwise")
            }
            .buttonStyle(.borderless)
            .help("重新采样")
        }
    }

    @ViewBuilder
    private func groupSection(_ group: PortGroup, report: ListReport) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Text(group.label)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text("\(group.ports.count)")
                    .font(.system(size: 9, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.tertiary)
                Spacer(minLength: 0)
            }
            ForEach(records(for: group, report: report)) { record in
                PanelRow(
                    record: record,
                    onCopy: { model.copy(port: record.port) },
                    onOpen: { model.open(port: record.port) },
                    onSignal: { model.terminate(record, signal: $0) }
                )
            }
        }
    }

    private func records(for group: PortGroup, report: ListReport) -> [PortRecord] {
        // 一个端口可能被多个 pid 同时监听：按记录展开，不能按端口去重，否则会丢行。
        report.ports
            .filter { ($0.groupKey ?? Grouping.key(cwd: $0.cwd, executable: $0.executable)) == group.key }
            .sorted { lhs, rhs in
                if lhs.port != rhs.port { return lhs.port < rhs.port }
                return (lhs.pid ?? 0) < (rhs.pid ?? 0)
            }
    }

    private var emptyState: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("没有可见的监听端口")
                .font(.system(size: 13, weight: .medium))
            Text("只枚举当前用户能读到的进程。root 与其他用户的端口不可见——macOS 的权限模型如此，本工具不 sudo。")
                .font(.system(size: 11))
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 12)
    }

    private var footer: some View {
        HStack(spacing: 6) {
            Text("仅本机 · 不 sudo")
                .font(.system(size: 9))
                .foregroundStyle(.tertiary)
            Spacer()
            if let report = model.report, !report.unavailable.isEmpty {
                let hidden = report.unavailable.map(\.count).reduce(0, +)
                Text("\(hidden) 个进程不可读")
                    .font(.system(size: 9))
                    .foregroundStyle(.tertiary)
            }
            Text("v\(AppVersion.value)")
                .font(.system(size: 9, design: .monospaced))
                .foregroundStyle(.tertiary)
        }
    }
}