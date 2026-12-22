import Darwin
import Foundation

public struct KillOutcome: Sendable {
    public let decision: KillDecision
    public let killed: Bool
    public let verified: Bool
    public let message: String?
    /// 杀前采样失败；与「不在监听」区分，CLI 据此退出 1 而不是 4。
    public let samplingError: String?

    public init(
        decision: KillDecision,
        killed: Bool,
        verified: Bool,
        message: String? = nil,
        samplingError: String? = nil
    ) {
        self.decision = decision
        self.killed = killed
        self.verified = verified
        self.message = message
        self.samplingError = samplingError
    }
}

public enum KillRunner {
    /// 杀前重新采样（不复用面板缓存），再判守卫、发信号、在窗口内重采样确认端口消失。
    /// `killed` 只表示信号已发出；`verified` 只在「没有任何 pid 再监听该端口」时为真。
    /// 重采样失败不算 verified——采样不到不等于端口消失。
    public static func execute(
        target: KillTarget,
        selfPid: Int32 = getpid(),
        callerUID: UInt32 = getuid(),
        verifyWindow: TimeInterval = 1.5,
        pollInterval: TimeInterval = 0.15,
        sample: (Int32, UInt32) -> SampleResult = { PortSampler.sample(selfPid: $0, callerUID: $1) },
        resolveUID: (Int32) -> UInt32? = { PortSampler.uid(for: $0) },
        sendSignal: (Int32, Int32) -> Int32 = { Darwin.kill($0, $1) }
    ) -> KillOutcome {
        let before = sample(selfPid, callerUID)
        if let error = before.error {
            return KillOutcome(
                decision: .deny(.notListening),
                killed: false,
                verified: false,
                message: "采样失败，未发送信号：\(error)",
                samplingError: error
            )
        }
        var resolvedUID: UInt32?
        if let pid = target.pid, !before.records.contains(where: { $0.pid == pid }) {
            resolvedUID = resolveUID(pid)
        }
        let context = KillContext(
            selfPid: selfPid,
            callerUID: callerUID,
            records: before.records,
            resolvedUID: resolvedUID
        )
        let decision = KillGuard.decide(target, context)
        guard case let .allow(pid, port) = decision, let signal = target.signal else {
            return KillOutcome(decision: decision, killed: false, verified: false)
        }

        if sendSignal(pid, signal.number) != 0 {
            let message = "信号发送失败：\(String(cString: strerror(errno)))"
            return KillOutcome(decision: decision, killed: false, verified: false, message: message)
        }

        var verified = false
        var verificationError: String?
        let deadline = Date().addingTimeInterval(verifyWindow)
        repeat {
            if pollInterval > 0 {
                Thread.sleep(forTimeInterval: pollInterval)
            }
            let after = sample(selfPid, callerUID)
            if let error = after.error {
                verificationError = error
                break
            }
            // 端口必须完全消失；换成另一个 pid 继续监听也算没消失。
            if !after.records.contains(where: { $0.port == port }) {
                verified = true
                break
            }
        } while Date() < deadline

        return KillOutcome(
            decision: decision,
            killed: true,
            verified: verified,
            message: verificationError.map { "重采样失败，未能确认端口消失：\($0)" },
            samplingError: nil
        )
    }
}