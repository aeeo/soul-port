import XCTest
@testable import SoulPortCore

final class KillRunnerTests: XCTestCase {
    private func record(pid: Int32, port: UInt16) -> PortRecord {
        PortRecord(
            port: port,
            family: "ipv4",
            address: "127.0.0.1",
            pid: pid,
            process: "node",
            executable: "/usr/bin/node",
            cwd: "/tmp/app",
            commandLine: "node server.js",
            uid: 501,
            canKill: true,
            reason: nil,
            groupKey: "/tmp/app"
        )
    }

    private func sample(_ records: [PortRecord], error: String? = nil) -> SampleResult {
        SampleResult(records: records, unreadablePids: 0, elapsedMs: 1, error: error)
    }

    func testVerifiedTrueWhenPortGone() {
        var calls = 0
        let outcome = KillRunner.execute(
            target: KillTarget(pid: 4242, port: 3000, signal: .term, confirmed: true),
            selfPid: 999,
            callerUID: 501,
            verifyWindow: 0.02,
            pollInterval: 0.001,
            sample: { _, _ in
                calls += 1
                return calls == 1 ? self.sample([self.record(pid: 4242, port: 3000)]) : self.sample([])
            },
            resolveUID: { _ in nil },
            sendSignal: { _, _ in 0 }
        )
        XCTAssertTrue(outcome.killed)
        XCTAssertTrue(outcome.verified)
    }

    func testVerifiedFalseWhenAnotherPidStillListens() {
        var calls = 0
        let outcome = KillRunner.execute(
            target: KillTarget(pid: 4242, port: 3000, signal: .term, confirmed: true),
            selfPid: 999,
            callerUID: 501,
            verifyWindow: 0.02,
            pollInterval: 0.001,
            sample: { _, _ in
                calls += 1
                return calls == 1
                    ? self.sample([self.record(pid: 4242, port: 3000)])
                    : self.sample([self.record(pid: 5353, port: 3000)])
            },
            resolveUID: { _ in nil },
            sendSignal: { _, _ in 0 }
        )
        XCTAssertTrue(outcome.killed)
        XCTAssertFalse(outcome.verified, "端口换了一个 pid 继续监听，不能算 verified")
    }

    func testSamplingFailureIsNotVerified() {
        var calls = 0
        let outcome = KillRunner.execute(
            target: KillTarget(pid: 4242, port: 3000, signal: .term, confirmed: true),
            selfPid: 999,
            callerUID: 501,
            verifyWindow: 0.02,
            pollInterval: 0.001,
            sample: { _, _ in
                calls += 1
                return calls == 1
                    ? self.sample([self.record(pid: 4242, port: 3000)])
                    : self.sample([], error: "boom")
            },
            resolveUID: { _ in nil },
            sendSignal: { _, _ in 0 }
        )
        XCTAssertTrue(outcome.killed)
        XCTAssertFalse(outcome.verified, "采样失败不能当成端口消失")
        XCTAssertEqual(outcome.message, "重采样失败，未能确认端口消失：boom")
    }

    func testPreKillSamplingFailureDoesNotSendSignal() {
        var sent = 0
        let outcome = KillRunner.execute(
            target: KillTarget(pid: 4242, port: 3000, signal: .term, confirmed: true),
            selfPid: 999,
            callerUID: 501,
            sample: { _, _ in self.sample([], error: "scan failed") },
            resolveUID: { _ in nil },
            sendSignal: { _, _ in
                sent += 1
                return 0
            }
        )
        XCTAssertEqual(sent, 0)
        XCTAssertFalse(outcome.killed)
        XCTAssertEqual(outcome.samplingError, "scan failed")
    }
}