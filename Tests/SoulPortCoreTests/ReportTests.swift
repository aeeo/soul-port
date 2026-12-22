import Darwin
import XCTest
@testable import SoulPortCore

final class ReportTests: XCTestCase {
    private func record(
        port: UInt16,
        pid: Int32?,
        cwd: String?,
        canKill: Bool = true,
        reason: String? = nil,
        uid: UInt32 = 501
    ) -> PortRecord {
        PortRecord(
            port: port,
            family: "ipv4",
            address: "127.0.0.1",
            pid: pid,
            process: "node",
            executable: "/opt/homebrew/bin/node",
            cwd: cwd,
            commandLine: "node server.js",
            uid: uid,
            canKill: canKill,
            reason: reason,
            groupKey: cwd
        )
    }

    func testListReportShape() throws {
        let records = [
            record(port: 3000, pid: 4242, cwd: "/tmp/a"),
            record(port: 3001, pid: 1, cwd: "/tmp/b", canKill: false, reason: "pid1", uid: 0),
        ]
        let sample = SampleResult(records: records, unreadablePids: 3, elapsedMs: 12, error: nil)
        let report = Reports.list(sample, now: Date(timeIntervalSince1970: 0))
        let json = try JSONSerialization.jsonObject(with: Reports.encode(report)) as? [String: Any]

        XCTAssertEqual(json?["version"] as? Int, 1)
        XCTAssertEqual(json?["generatedAt"] as? String, "1970-01-01T00:00:00Z")
        XCTAssertEqual(json?["sampledMs"] as? Int, 12)
        let host = json?["host"] as? [String: Any]
        XCTAssertEqual(host?["uid"] as? Int, Int(getuid()))

        let ports = try XCTUnwrap(json?["ports"] as? [[String: Any]])
        XCTAssertEqual(ports.count, 2)
        XCTAssertEqual(ports[0]["port"] as? Int, 3000)
        XCTAssertEqual(ports[0]["protocol"] as? String, "tcp")
        XCTAssertEqual(ports[0]["canKill"] as? Bool, true)
        XCTAssertTrue(ports[0]["reason"] is NSNull)
        XCTAssertEqual(ports[1]["reason"] as? String, "pid1")
        XCTAssertEqual(ports[1]["canKill"] as? Bool, false)

        let groups = try XCTUnwrap(json?["groups"] as? [[String: Any]])
        XCTAssertEqual(groups.count, 2)
        let unavailable = try XCTUnwrap(json?["unavailable"] as? [[String: Any]])
        XCTAssertEqual(unavailable.first?["count"] as? Int, 3)
        XCTAssertEqual(unavailable.first?["reason"] as? String, "permission")
    }

    func testOptionalFieldsEncodeAsNull() throws {
        let record = PortRecord(
            port: 5000,
            family: "ipv6",
            address: "::1",
            pid: nil,
            process: nil,
            executable: nil,
            cwd: nil,
            commandLine: nil,
            uid: 0,
            canKill: false,
            reason: "permission",
            groupKey: "unknown"
        )
        let sample = SampleResult(records: [record], unreadablePids: 0, elapsedMs: 1, error: nil)
        let report = Reports.list(sample)
        let json = try JSONSerialization.jsonObject(with: Reports.encode(report)) as? [String: Any]
        let ports = try XCTUnwrap(json?["ports"] as? [[String: Any]])
        XCTAssertTrue(ports[0]["pid"] is NSNull)
        XCTAssertTrue(ports[0]["cwd"] is NSNull)
        XCTAssertTrue(ports[0]["commandLine"] is NSNull)
    }

    func testFindReportShape() throws {
        let records = [record(port: 3000, pid: 4242, cwd: "/tmp/a")]
        let sample = SampleResult(records: records, unreadablePids: 0, elapsedMs: 1, error: nil)
        let report = Reports.find(port: 3000, sample: sample)
        let json = try JSONSerialization.jsonObject(with: Reports.encode(report)) as? [String: Any]
        XCTAssertEqual(json?["version"] as? Int, 1)
        XCTAssertEqual(json?["port"] as? Int, 3000)
        XCTAssertEqual((json?["matches"] as? [[String: Any]])?.count, 1)
    }

    func testErrorReportIncludesNullAndPids() throws {
        let detail = ErrorDetail(code: "ambiguous", reason: "ambiguous", pid: nil, port: 8799, pids: [11, 22])
        let json = try JSONSerialization.jsonObject(with: Reports.encode(ErrorReport(error: detail))) as? [String: Any]
        let error = try XCTUnwrap(json?["error"] as? [String: Any])
        XCTAssertTrue(error["pid"] is NSNull)
        XCTAssertEqual(error["port"] as? Int, 8799)
        XCTAssertEqual(error["pids"] as? [Int], [11, 22])
    }

    func testKillReportShape() throws {
        let report = KillReport(
            killed: true,
            pid: 4242,
            port: 3000,
            signal: "TERM",
            verified: true,
            at: "2026-11-27T15:00:00Z"
        )
        let json = try JSONSerialization.jsonObject(with: Reports.encode(report)) as? [String: Any]
        XCTAssertEqual(json?["version"] as? Int, 1)
        XCTAssertEqual(json?["killed"] as? Bool, true)
        XCTAssertEqual(json?["pid"] as? Int, 4242)
        XCTAssertEqual(json?["signal"] as? String, "TERM")
        XCTAssertEqual(json?["verified"] as? Bool, true)
    }

    func testCommandLineTruncation() {
        let long = String(repeating: "a", count: 600)
        let text = PortRecord.truncateCommandLine(long)
        XCTAssertEqual(text.count, 512)
        XCTAssertTrue(text.hasSuffix("…"))
        XCTAssertEqual(PortRecord.truncateCommandLine("node server.js"), "node server.js")
    }
}