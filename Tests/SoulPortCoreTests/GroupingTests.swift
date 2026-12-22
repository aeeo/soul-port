import XCTest
@testable import SoulPortCore

final class GroupingTests: XCTestCase {
    private let home = "/Users/tester"

    private func record(
        port: UInt16,
        cwd: String?,
        executable: String? = "/opt/homebrew/bin/node"
    ) -> PortRecord {
        PortRecord(
            port: port,
            family: "ipv4",
            address: "127.0.0.1",
            pid: Int32(port),
            process: "node",
            executable: executable,
            cwd: cwd,
            commandLine: "node server.js",
            uid: 501,
            canKill: true,
            reason: nil,
            groupKey: nil
        )
    }

    func testCwdHasPriority() {
        XCTAssertEqual(Grouping.key(cwd: "/tmp/app", executable: "/bin/node"), "/tmp/app")
    }

    func testRootCwdFallsBackToExecutableDirectory() {
        XCTAssertEqual(Grouping.key(cwd: "/", executable: "/opt/homebrew/bin/node"), "/opt/homebrew/bin")
    }

    func testMissingBothUsesUnknown() {
        XCTAssertEqual(Grouping.key(cwd: nil, executable: nil), "unknown")
        XCTAssertEqual(Grouping.key(cwd: "", executable: ""), "unknown")
        XCTAssertEqual(Grouping.key(cwd: "/", executable: "/"), "unknown")
    }

    func testLabelShortensHome() {
        XCTAssertEqual(Grouping.label(for: "/Users/tester/Git/app", home: home), "~/Git/app")
        XCTAssertEqual(Grouping.label(for: "/Users/tester", home: home), "~")
    }

    func testLabelOutsideHomeStaysAbsolute() {
        XCTAssertEqual(Grouping.label(for: "/tmp/app", home: home), "/tmp/app")
        XCTAssertEqual(Grouping.label(for: "unknown", home: home), "未知来源")
    }

    func testGroupsSortedByCountThenKeyWithUnknownLast() {
        let records = [
            record(port: 3001, cwd: "/tmp/b"),
            record(port: 3002, cwd: "/tmp/a"),
            record(port: 3003, cwd: "/tmp/b"),
            record(port: 3004, cwd: nil, executable: nil),
            record(port: 3005, cwd: "/tmp/c"),
        ]
        let groups = Grouping.groups(from: records, home: home)
        XCTAssertEqual(groups.map(\.key), ["/tmp/b", "/tmp/a", "/tmp/c", "unknown"])
        XCTAssertEqual(groups[0].ports, [3001, 3003])
        XCTAssertEqual(groups.last?.label, "未知来源")
    }

    func testSamePortWithTwoPidsCountsOnceInGroup() {
        let records = [record(port: 3000, cwd: "/tmp/a"), record(port: 3000, cwd: "/tmp/a")]
        let groups = Grouping.groups(from: records, home: home)
        XCTAssertEqual(groups.first?.ports, [3000], "组内端口去重；两条记录仍各自成行")
    }

    func testGroupPortsAscending() {
        let records = [record(port: 9000, cwd: "/tmp/a"), record(port: 3000, cwd: "/tmp/a")]
        let groups = Grouping.groups(from: records, home: home)
        XCTAssertEqual(groups.first?.ports, [3000, 9000])
    }
}