import Foundation
import XCTest
import SoulPortSys
@testable import SoulPortCore

final class DecodeTests: XCTestCase {
    private struct Expected: Codable {
        let pid: Int32
        let port: UInt16
        let family: UInt8
        let state: UInt8
        let fdCount: Int
        let firstFd: Int32
        let argc: Int
        let argv0: String
        let commandLinePrefix: String
        let cwd: String
    }

    private func fixture(_ name: String) throws -> Data {
        let base = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures")
        return try FixtureDumper.readHex(at: base.appendingPathComponent(name))
    }

    private func expected() throws -> Expected {
        let base = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures")
        let data = try Data(contentsOf: base.appendingPathComponent("expected.json"))
        return try JSONDecoder().decode(Expected.self, from: data)
    }

    func testFdListDecode() throws {
        let data = try fixture("fdlist.hex")
        let expected = try expected()
        var fds = [Int32](repeating: 0, count: 65536)
        let count = data.withUnsafeBytes { raw in
            fds.withUnsafeMutableBufferPointer { out in
                soul_port_decode_fdlist(raw.baseAddress, raw.count, out.baseAddress, Int32(out.count))
            }
        }
        XCTAssertEqual(Int(count), expected.fdCount)
        XCTAssertEqual(fds.first, expected.firstFd)
    }

    func testFdListRejectsMisalignedBuffer() {
        var bytes = [UInt8](repeating: 0, count: 9)
        let count = bytes.withUnsafeBytes { raw in
            soul_port_decode_fdlist(raw.baseAddress, raw.count, nil, 0)
        }
        XCTAssertLessThan(count, 0)
    }

    func testSocketInfoDecode() throws {
        let data = try fixture("socketinfo.hex")
        let expected = try expected()
        var listener = soul_listener()
        let result = data.withUnsafeBytes { raw in
            soul_port_decode_socketinfo(raw.baseAddress, raw.count, expected.pid, &listener)
        }
        XCTAssertEqual(result, 1)
        XCTAssertEqual(listener.pid, expected.pid)
        XCTAssertEqual(listener.port, expected.port)
        XCTAssertEqual(listener.family, expected.family)
        XCTAssertEqual(listener.state, expected.state)
        XCTAssertFalse(String(cString: withUnsafeBytes(of: listener.address) { raw in
            raw.bindMemory(to: CChar.self).baseAddress!
        }).isEmpty)
    }

    func testSocketInfoRejectsShortBuffer() throws {
        let data = try fixture("socketinfo.hex")
        var listener = soul_listener()
        let result = data.prefix(16).withUnsafeBytes { raw in
            soul_port_decode_socketinfo(raw.baseAddress, raw.count, 1, &listener)
        }
        XCTAssertLessThan(result, 0)
    }

    func testProcArgsDecode() throws {
        let data = try fixture("procargs2.hex")
        let expected = try expected()
        var line = [CChar](repeating: 0, count: 16384)
        let argc = data.withUnsafeBytes { raw in
            soul_port_parse_args(raw.baseAddress, raw.count, &line, line.count)
        }
        XCTAssertEqual(Int(argc), expected.argc)
        let text = String(cString: line)
        XCTAssertTrue(text.hasPrefix(expected.argv0), "命令行前缀不符：\(text.prefix(80))")
        XCTAssertTrue(text.hasPrefix(expected.commandLinePrefix))
    }

    func testProcArgsRejectsEmptyBuffer() {
        var line = [CChar](repeating: 0, count: 64)
        let argc = soul_port_parse_args(nil, 0, &line, line.count)
        XCTAssertLessThan(argc, 0)
    }
}