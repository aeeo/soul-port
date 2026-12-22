//! 结束进程：杀前重新采样 → 守卫 → `TerminateProcess` → 1.5s 重采样确认端口消失。
//!
//! Windows 没有 SIGTERM/SIGKILL：CLI/MCP 的 `--signal TERM|KILL` 仍被接受（兼容调用方），
//! 实际一律调用 `TerminateProcess` 强制结束。`killed` 只表示调用成功；
//! `verified` 只在「原始监听表里没有任何 pid 再监听该端口」时为真（不区分用户），
//! 读取监听表失败不算 verified。

use std::time::{Duration, Instant};

use crate::guard::{KillContext, KillDecision, KillGuard, KillTarget};
use crate::sampler::{self, ListenerEntry, SampleResult, SamplingIdentity};
use crate::win;

pub struct KillOutcome {
    pub decision: KillDecision,
    pub killed: bool,
    pub verified: bool,
    pub message: Option<String>,
    /// 杀前采样失败；与「不在监听」区分，CLI 据此退出 1 而不是 4。
    pub sampling_error: Option<String>,
}

/// 真实环境：当前用户身份、真实可见采样、真实原始监听表、真实 `TerminateProcess`。
pub fn execute_default(target: &KillTarget, self_pid: i32) -> KillOutcome {
    let identity = match SamplingIdentity::current() {
        Ok(identity) => identity,
        Err(err) => {
            return KillOutcome {
                decision: KillDecision::Deny(crate::guard::KillDenyReason::NotListening),
                killed: false,
                verified: false,
                message: Some(format!("读取当前用户 SID 失败，未终止进程：{err}")),
                sampling_error: Some(format!("读取当前用户 SID 失败：{err}")),
            };
        }
    };
    execute(
        target,
        self_pid,
        identity.uid,
        Duration::from_millis(1500),
        Duration::from_millis(150),
        || sampler::sample(),
        || sampler::raw_listener_entries(),
        |pid| win::process_uid(pid),
        |pid| win::terminate_pid(pid),
    )
}

/// 逻辑主体；采样、原始监听表、结束动作可注入，便于纯函数/单元测试。
#[allow(clippy::too_many_arguments)]
pub fn execute<FS, FL, FR, FK>(
    target: &KillTarget,
    self_pid: i32,
    caller_uid: u32,
    verify_window: Duration,
    poll_interval: Duration,
    sample: FS,
    all_listeners: FL,
    resolve_uid: FR,
    send_terminate: FK,
) -> KillOutcome
where
    FS: Fn() -> SampleResult,
    FL: Fn() -> Result<Vec<ListenerEntry>, String>,
    FR: Fn(i32) -> Option<u32>,
    FK: Fn(i32) -> Result<(), String>,
{
    let before = sample();
    if let Some(error) = before.error.clone() {
        return KillOutcome {
            decision: KillDecision::Deny(crate::guard::KillDenyReason::NotListening),
            killed: false,
            verified: false,
            message: Some(format!("采样失败，未终止进程：{error}")),
            sampling_error: Some(error),
        };
    }
    let raw_before = match all_listeners() {
        Ok(entries) => entries,
        Err(error) => {
            let detail = format!("读取监听表失败：{error}");
            return KillOutcome {
                decision: KillDecision::Deny(crate::guard::KillDenyReason::NotListening),
                killed: false,
                verified: false,
                message: Some(format!("读取监听表失败，未终止进程：{error}")),
                sampling_error: Some(detail),
            };
        }
    };

    // 显式 pid 不在可见记录里时探测它的 uid；只给 port 且原始监听表里只有一个隐藏 pid 时
    // 也探测它，供守卫判断是否属于当前用户。
    let resolved_uid = match target.pid {
        Some(pid) if !before.records.iter().any(|record| record.pid == Some(pid)) => {
            resolve_uid(pid)
        }
        None => {
            let pids = target
                .port
                .map(|port| sampler::pids_for_port(&raw_before, port))
                .unwrap_or_default();
            if pids.len() == 1 {
                let pid = pids[0];
                if !before.records.iter().any(|record| record.pid == Some(pid)) {
                    resolve_uid(pid)
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    };

    let context = KillContext {
        self_pid,
        caller_uid,
        records: &before.records,
        resolved_uid,
        all_listeners: &raw_before,
    };
    let decision = KillGuard::decide(target, &context);
    let KillDecision::Allow { pid, port } = decision else {
        return KillOutcome {
            decision,
            killed: false,
            verified: false,
            message: None,
            sampling_error: None,
        };
    };

    if let Err(error) = send_terminate(pid) {
        return KillOutcome {
            decision,
            killed: false,
            verified: false,
            message: Some(format!("终止进程失败：{error}")),
            sampling_error: None,
        };
    }

    // 用原始监听表（不按 SID 过滤）确认端口彻底消失：其他用户/系统进程继续监听也算没消失。
    let mut verified = false;
    let mut verification_error: Option<String> = None;
    let deadline = Instant::now() + verify_window;
    loop {
        if !poll_interval.is_zero() {
            std::thread::sleep(poll_interval);
        }
        let raw_after = match all_listeners() {
            Ok(entries) => entries,
            Err(error) => {
                verification_error = Some(format!("读取监听表失败：{error}"));
                break;
            }
        };
        if !raw_after.iter().any(|entry| entry.port == port) {
            verified = true;
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
    }

    KillOutcome {
        decision,
        killed: true,
        verified,
        message: verification_error.map(|error| format!("重采样失败，未能确认端口消失：{error}")),
        sampling_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::{KillDenyReason, KillSignal};
    use crate::model::PortRecord;
    use std::cell::RefCell;

    const CALLER_UID: u32 = 1000;
    const SELF_PID: i32 = 9999;

    fn record(port: u16, pid: i32, uid: u32) -> PortRecord {
        PortRecord {
            port,
            protocol: "tcp".into(),
            family: "ipv4".into(),
            address: "127.0.0.1".into(),
            also_ipv6: false,
            pid: Some(pid),
            process: Some("node.exe".into()),
            executable: None,
            cwd: None,
            command_line: None,
            uid,
            sid: None,
            can_kill: uid == CALLER_UID,
            reason: None,
            group_key: None,
        }
    }

    fn sample(records: Vec<PortRecord>) -> SampleResult {
        SampleResult {
            records,
            unreadable_pids: 0,
            other_user_pids: 0,
            elapsed_ms: 1,
            error: None,
        }
    }

    fn entries(records: &[PortRecord]) -> Vec<ListenerEntry> {
        let mut entries: Vec<ListenerEntry> = records
            .iter()
            .filter_map(|record| {
                record.pid.map(|pid| ListenerEntry {
                    pid,
                    port: record.port,
                })
            })
            .collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    fn target(pid: Option<i32>, port: Option<u16>, confirmed: bool) -> KillTarget {
        KillTarget::new(pid, port, Some(KillSignal::Term), confirmed)
    }

    fn run_sequence(
        target: &KillTarget,
        before: &SampleResult,
        raw_before: Result<Vec<ListenerEntry>, String>,
        raw_after: Result<Vec<ListenerEntry>, String>,
        resolved_uid: Option<u32>,
        terminate_ok: bool,
    ) -> (KillOutcome, Vec<i32>) {
        let sample_once = before.clone();
        let raw_queue = RefCell::new(vec![raw_before, raw_after]);
        let calls: RefCell<Vec<i32>> = RefCell::new(Vec::new());
        let outcome = execute(
            target,
            SELF_PID,
            CALLER_UID,
            Duration::from_millis(120),
            Duration::from_millis(10),
            || sample_once.clone(),
            || {
                let mut queue = raw_queue.borrow_mut();
                if queue.len() > 1 {
                    queue.remove(0)
                } else {
                    queue[0].clone()
                }
            },
            |_| resolved_uid,
            |pid| {
                calls.borrow_mut().push(pid);
                if terminate_ok {
                    Ok(())
                } else {
                    Err("拒绝访问".to_string())
                }
            },
        );
        (outcome, calls.into_inner())
    }

    #[test]
    fn allow_terminates_and_verifies_port_gone() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let (outcome, calls) = run_sequence(
            &target(Some(1234), Some(3000), true),
            &before,
            Ok(entries(&before.records)),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Allow {
                pid: 1234,
                port: 3000
            }
        ));
        assert!(outcome.killed);
        assert!(outcome.verified);
        assert_eq!(calls, vec![1234]);
        assert!(outcome.message.is_none());
        assert!(outcome.sampling_error.is_none());
    }

    #[test]
    fn verify_is_false_when_port_still_listening() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let after = sample(vec![record(3000, 5678, CALLER_UID)]);
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Ok(entries(&before.records)),
            Ok(entries(&after.records)),
            None,
            true,
        );
        assert!(outcome.killed);
        assert!(!outcome.verified, "换成另一个 pid 继续监听也算没消失");
        assert_eq!(calls, vec![1234]);
    }

    #[test]
    fn verified_false_when_only_hidden_pid_still_listens() {
        // 可见记录已经为空，但原始监听表里还有其他用户/系统 pid 监听同一端口：
        // verified 必须为 false（这是「只重采样可见记录」会漏掉的情况）。
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let hidden = vec![ListenerEntry {
            pid: 7777,
            port: 3000,
        }];
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Ok(entries(&before.records)),
            Ok(hidden),
            None,
            true,
        );
        assert!(outcome.killed);
        assert!(
            !outcome.verified,
            "隐藏 pid 仍在监听时 verified 必须为 false"
        );
        assert_eq!(calls, vec![1234]);
    }

    #[test]
    fn ambiguity_counts_hidden_pids_from_raw_table() {
        // 可见记录里只有当前用户的一个 pid，但原始监听表同端口还有隐藏 pid：
        // 只给 port 必须判歧义并拒绝，不能等价成「只有一个可见 pid」。
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let raw = vec![
            ListenerEntry {
                pid: 1234,
                port: 3000,
            },
            ListenerEntry {
                pid: 7777,
                port: 3000,
            },
        ];
        let (outcome, calls) = run_sequence(
            &target(None, Some(3000), true),
            &before,
            Ok(raw),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::Ambiguous)
        ));
        assert!(!outcome.killed);
        assert!(calls.is_empty());
    }

    #[test]
    fn denies_without_calling_terminate() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let raw = entries(&before.records);
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, false),
            &before,
            Ok(raw.clone()),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::NeedsConfirm)
        ));
        assert!(!outcome.killed);
        assert!(calls.is_empty());

        let (outcome, calls) = run_sequence(
            &target(Some(4), None, true),
            &before,
            Ok(raw.clone()),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::SystemProcess)
        ));
        assert!(calls.is_empty());

        let (outcome, calls) = run_sequence(
            &target(Some(5678), None, true),
            &before,
            Ok(raw.clone()),
            Ok(vec![]),
            Some(2000),
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::Permission)
        ));
        assert!(calls.is_empty());

        let (outcome, calls) = run_sequence(
            &target(Some(1234), Some(4000), true),
            &before,
            Ok(raw.clone()),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::Mismatch)
        ));
        assert!(calls.is_empty());

        let ambiguous_before = sample(vec![
            record(3000, 1234, CALLER_UID),
            record(3000, 5678, CALLER_UID),
        ]);
        let (outcome, calls) = run_sequence(
            &target(None, Some(3000), true),
            &ambiguous_before,
            Ok(entries(&ambiguous_before.records)),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::Ambiguous)
        ));
        assert!(calls.is_empty());
    }

    #[test]
    fn terminate_failure_reports_killed_false() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Ok(entries(&before.records)),
            Ok(vec![]),
            None,
            false,
        );
        assert!(matches!(outcome.decision, KillDecision::Allow { .. }));
        assert!(!outcome.killed);
        assert!(!outcome.verified);
        assert_eq!(calls, vec![1234]);
        assert!(outcome.message.as_deref().unwrap().contains("拒绝访问"));
    }

    #[test]
    fn sampling_failure_is_distinct_from_not_listening() {
        let mut before = sample(vec![]);
        before.error = Some("读取失败".to_string());
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Ok(vec![]),
            Ok(vec![]),
            None,
            true,
        );
        assert!(matches!(
            outcome.decision,
            KillDecision::Deny(KillDenyReason::NotListening)
        ));
        assert!(!outcome.killed);
        assert!(calls.is_empty());
        assert_eq!(outcome.sampling_error.as_deref(), Some("读取失败"));
    }

    #[test]
    fn raw_table_failure_before_kill_is_sampling_error() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let (outcome, calls) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Err("枚举失败".to_string()),
            Ok(vec![]),
            None,
            true,
        );
        assert!(!outcome.killed);
        assert!(calls.is_empty());
        assert!(outcome
            .sampling_error
            .as_deref()
            .unwrap()
            .contains("读取监听表失败"));
    }

    #[test]
    fn verification_raw_failure_leaves_verified_false() {
        let before = sample(vec![record(3000, 1234, CALLER_UID)]);
        let (outcome, _) = run_sequence(
            &target(Some(1234), None, true),
            &before,
            Ok(entries(&before.records)),
            Err("重采样失败".to_string()),
            None,
            true,
        );
        assert!(outcome.killed);
        assert!(!outcome.verified);
        assert!(outcome.message.as_deref().unwrap().contains("重采样失败"));
    }
}
