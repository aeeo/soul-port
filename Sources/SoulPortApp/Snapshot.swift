import AppKit
import Foundation
import SoulPortCore
import SwiftUI

/// `--snapshot <png>`：用 ImageRenderer 离屏渲染面板，不依赖屏幕录制权限。
enum Snapshot {
    @MainActor
    static func render(to path: String) {
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.accessory)

        let sample = PortSampler.sample()
        if let error = sample.error {
            FileHandle.standardError.write(Data("[soul-port] 采样失败：\(error)\n".utf8))
            exit(1)
        }
        let report = Reports.list(sample)
        let model = PanelModel(report: report, allowsActions: false)
        let view = ContentView(model: model).frame(width: 460, height: 540)
        let renderer = ImageRenderer(content: view)
        renderer.scale = 2

        guard let image = renderer.nsImage,
              let tiff = image.tiffRepresentation,
              let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else {
            FileHandle.standardError.write(Data("[soul-port] 面板渲染失败\n".utf8))
            exit(1)
        }

        let url = URL(fileURLWithPath: path)
        do {
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            try png.write(to: url)
        } catch {
            FileHandle.standardError.write(Data("[soul-port] 写入 \(path) 失败：\(error.localizedDescription)\n".utf8))
            exit(1)
        }
        print("snapshot \(path) ports=\(report.ports.count) groups=\(report.groups.count)")
    }
}