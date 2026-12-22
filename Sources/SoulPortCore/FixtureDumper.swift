import Foundation
import SoulPortSys

/// 生成缓冲区解析夹具：抓一次真实 `proc_fdinfo[]` / `socket_fdinfo` / `KERN_PROCARGS2`，
/// 写成十六进制文本 + expected.json。只在开发时跑一次，产物入库，测试不再依赖本机环境。
public enum FixtureDumper {
    public struct Expected: Codable, Sendable {
        public let pid: Int32
        public let port: UInt16
        public let family: UInt8
        public let state: UInt8
        public let fdCount: Int
        public let firstFd: Int32
        public let argc: Int
        public let argv0: String
        public let commandLinePrefix: String
        public let cwd: String
    }

    public enum DumpError: LocalizedError {
        case failed(String)
        public var errorDescription: String? {
            switch self {
            case .failed(let message): return message
            }
        }
    }

    public static func dump(to directory: URL, pid requestedPid: Int32? = nil) throws -> Expected {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)

        let pid: Int32
        if let requestedPid {
            pid = requestedPid
        } else if let first = PortSampler.sample().records.first?.pid {
            pid = first
        } else {
            throw DumpError.failed("本机没有可用的监听进程；先用 --pid 指定一个")
        }

        let fdBufferSize = 131072 * 8
        var fdBuffer = [UInt8](repeating: 0, count: fdBufferSize)
        let fdBytes = fdBuffer.withUnsafeMutableBytes { raw -> Int in
            Int(soul_port_raw_fdlist(pid, raw.baseAddress, raw.count))
        }
        guard fdBytes > 0 else {
            throw DumpError.failed("读取 pid \(pid) 的 fd 表失败（\(fdBytes)）")
        }
        let fdData = Data(fdBuffer.prefix(fdBytes))

        var fdNumbers = [Int32](repeating: 0, count: 131072)
        let socketFdCount = fdData.withUnsafeBytes { raw -> Int32 in
            soul_port_decode_fdlist(raw.baseAddress, raw.count, &fdNumbers, Int32(fdNumbers.count))
        }
        guard socketFdCount > 0 else {
            throw DumpError.failed("pid \(pid) 没有 socket fd")
        }

        var socketData: Data?
        var listener = soul_listener()
        for index in 0..<min(Int(socketFdCount), fdNumbers.count) {
            var buffer = [UInt8](repeating: 0, count: 2048)
            let bytes = buffer.withUnsafeMutableBytes { raw -> Int in
                Int(soul_port_raw_socketinfo(pid, fdNumbers[index], raw.baseAddress, raw.count))
            }
            guard bytes > 0 else { continue }
            let data = Data(buffer.prefix(bytes))
            let isListener = data.withUnsafeBytes { raw -> Int32 in
                soul_port_decode_socketinfo(raw.baseAddress, raw.count, pid, &listener)
            }
            if isListener == 1 {
                socketData = data
                break
            }
        }
        guard let socketData else {
            throw DumpError.failed("pid \(pid) 没有 TCP 监听 socket")
        }

        var argsBuffer = [UInt8](repeating: 0, count: 16384)
        let argsBytes = argsBuffer.withUnsafeMutableBytes { raw -> Int in
            Int(soul_port_raw_procargs(pid, raw.baseAddress, raw.count))
        }
        guard argsBytes > 0 else {
            throw DumpError.failed("读取 pid \(pid) 的命令行失败（\(argsBytes)）")
        }
        let argsData = Data(argsBuffer.prefix(argsBytes))
        var commandLine = [CChar](repeating: 0, count: 8192)
        let argc = argsData.withUnsafeBytes { raw -> Int32 in
            soul_port_parse_args(raw.baseAddress, raw.count, &commandLine, commandLine.count)
        }
        guard argc > 0 else {
            throw DumpError.failed("解析 pid \(pid) 的命令行失败")
        }

        var cwdBuffer = [CChar](repeating: 0, count: 4096)
        let cwdRC = soul_port_pid_cwd(pid, &cwdBuffer, cwdBuffer.count)
        let cwd = cwdRC == 0 ? String(cString: cwdBuffer) : ""

        let commandLineText = String(cString: commandLine)
        let argv0 = commandLineText.split(separator: " ").first.map(String.init) ?? ""
        let expected = Expected(
            pid: pid,
            port: listener.port,
            family: listener.family,
            state: listener.state,
            fdCount: Int(socketFdCount),
            firstFd: fdNumbers[0],
            argc: Int(argc),
            argv0: argv0,
            commandLinePrefix: String(commandLineText.prefix(80)),
            cwd: cwd
        )

        try writeHex(fdData, to: directory.appendingPathComponent("fdlist.hex"))
        try writeHex(socketData, to: directory.appendingPathComponent("socketinfo.hex"))
        try writeHex(argsData, to: directory.appendingPathComponent("procargs2.hex"))
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        try encoder.encode(expected).write(to: directory.appendingPathComponent("expected.json"))

        return expected
    }

    private static func writeHex(_ data: Data, to url: URL) throws {
        var lines: [String] = []
        var current = ""
        for (index, byte) in data.enumerated() {
            current += String(format: "%02x", byte)
            if (index + 1) % 32 == 0 {
                lines.append(current)
                current = ""
            }
        }
        if !current.isEmpty { lines.append(current) }
        try (lines.joined(separator: "\n") + "\n").write(to: url, atomically: true, encoding: .utf8)
    }

    public static func readHex(at url: URL) throws -> Data {
        let text = try String(contentsOf: url, encoding: .utf8)
        let cleaned = text.filter { !$0.isWhitespace }
        guard cleaned.count % 2 == 0 else {
            throw DumpError.failed("\(url.lastPathComponent) 不是偶数长度的十六进制")
        }
        var data = Data(capacity: cleaned.count / 2)
        var index = cleaned.startIndex
        while index < cleaned.endIndex {
            let next = cleaned.index(index, offsetBy: 2)
            guard let byte = UInt8(cleaned[index..<next], radix: 16) else {
                throw DumpError.failed("\(url.lastPathComponent) 含非十六进制字符")
            }
            data.append(byte)
            index = next
        }
        return data
    }
}