import XCTest
@testable import SoulPortCore

final class KillGuardTests: XCTestCase {
    private let selfPid: Int32 = 999
    private let callerUID: UInt32 = 501

    private func record(
        port: UInt16 = 3000,
        pid: Int32? = 4242,
        uid: UInt32 = 501,
        canKill: Bool = true,
        reason: String? = nil
    ) -> PortRecord {
        PortRecord(
            port: port,
            family: "ipv4",
            address: "127.0.0.1",
            pid: pid,
            process: "node",
            executable: "/opt/homebrew/bin/node",
            cwd: "/tmp/app",
            commandLine: "node server.js",
            uid: uid,
            canKill: canKill,
            reason: reason,
            groupKey: "/tmp/app"
        )
    }

    private func context(_ records: [PortRecord], resolvedUID: UInt32? = nil) -> KillContext {
        KillContext(selfPid: selfPid, callerUID: callerUID, records: records, resolvedUID: resolvedUID)
    }

    func testUnsupportedSignal() {
        let target = KillTarget(pid: 4242, signal: nil, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record()])), .deny(.unsupportedSignal))
    }

    func testNeedsConfirm() {
        let target = KillTarget(pid: 4242, signal: .term, confirmed: false)
        XCTAssertEqual(KillGuard.decide(target, context([record()])), .deny(.needsConfirm))
    }

    func testPidOne() {
        let target = KillTarget(pid: 1, signal: .kill, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(pid: 1)])), .deny(.pid1))
    }

    func testSelfProcess() {
        let target = KillTarget(pid: selfPid, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(pid: selfPid)])), .deny(.selfProcess))
    }

    func testForeignUIDFromRecord() {
        let target = KillTarget(pid: 4242, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(uid: 0)])), .deny(.permission))
    }

    func testForeignUIDResolvedWhenRecordInvisible() {
        // root 端口不在采样集合里，但只读探测到了 uid=0：仍须拒绝。
        let target = KillTarget(pid: 77, signal: .kill, confirmed: true)
        XCTAssertEqual(
            KillGuard.decide(target, context([], resolvedUID: 0)),
            .deny(.permission)
        )
    }

    func testPortNotListening() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 4000)])), .deny(.notListening))
    }

    func testPortOnlyOneMatchAllowed() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 3000)])), .allow(pid: 4242, port: 3000))
    }

    func testPortAmbiguousAcrossPids() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        let records = [record(pid: 4242), record(pid: 5353)]
        XCTAssertEqual(KillGuard.decide(target, context(records)), .deny(.ambiguous))
    }

    func testPortOnlyResolvedPidOneDenied() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 3000, pid: 1)])), .deny(.pid1))
    }

    func testPortOnlyResolvedSelfDenied() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        XCTAssertEqual(
            KillGuard.decide(target, context([record(port: 3000, pid: selfPid)])),
            .deny(.selfProcess)
        )
    }

    func testPortWithSamePidTwiceIsNotAmbiguous() {
        let target = KillTarget(port: 3000, signal: .term, confirmed: true)
        let records = [record(pid: 4242), record(pid: 4242)]
        XCTAssertEqual(KillGuard.decide(target, context(records)), .allow(pid: 4242, port: 3000))
    }

    func testPidNotListening() {
        let target = KillTarget(pid: 4242, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(pid: 5353)])), .deny(.notListening))
    }

    func testPidPortMismatch() {
        let target = KillTarget(pid: 4242, port: 4000, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 3000)])), .deny(.mismatch))
    }

    func testPidPortMatchAllowed() {
        let target = KillTarget(pid: 4242, port: 3000, signal: .kill, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 3000)])), .allow(pid: 4242, port: 3000))
    }

    func testPidOnlyAllowedUsesRecordPort() {
        let target = KillTarget(pid: 4242, signal: .term, confirmed: true)
        XCTAssertEqual(KillGuard.decide(target, context([record(port: 8080)])), .allow(pid: 4242, port: 8080))
    }

    func testDerivedReasonMatchesGuardRules() {
        XCTAssertEqual(
            KillGuard.derivedReason(pid: 1, uid: callerUID, selfPid: selfPid, callerUID: callerUID),
            .pid1
        )
        XCTAssertEqual(
            KillGuard.derivedReason(pid: selfPid, uid: callerUID, selfPid: selfPid, callerUID: callerUID),
            .selfProcess
        )
        XCTAssertEqual(
            KillGuard.derivedReason(pid: 4242, uid: 0, selfPid: selfPid, callerUID: callerUID),
            .permission
        )
        XCTAssertNil(
            KillGuard.derivedReason(pid: 4242, uid: callerUID, selfPid: selfPid, callerUID: callerUID)
        )
    }

    func testExitCodes() {
        XCTAssertEqual(KillDenyReason.needsConfirm.exitCode, 2)
        XCTAssertEqual(KillDenyReason.unsupportedSignal.exitCode, 2)
        XCTAssertEqual(KillDenyReason.notListening.exitCode, 4)
        XCTAssertEqual(KillDenyReason.pid1.exitCode, 5)
        XCTAssertEqual(KillDenyReason.selfProcess.exitCode, 5)
        XCTAssertEqual(KillDenyReason.permission.exitCode, 5)
        XCTAssertEqual(KillDenyReason.mismatch.exitCode, 5)
        XCTAssertEqual(KillDenyReason.ambiguous.exitCode, 6)
    }
}