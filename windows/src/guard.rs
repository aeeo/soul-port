//! KillGuard：纯函数，无 I/O；判定矩阵自上而下，第一条命中即返回。
//!
//! 与 macOS `KillGuard.swift` 的矩阵一致，Windows 额外拒绝 pid 0 / 1 / 4
//! （System Idle、System 与 Windows 不使用的 pid 1），理由为 `systemProcess`（pid 1 仍是
//! `pid1`，保持原字段语义）。权限比较的是 SID 派生的 `uid`；采样时的可见性用 `EqualSid`
//! 直接比较 SID，`uid` 只是它在 JSON 里的稳定数值表示。

use serde::{Deserialize, Serialize};

use crate::model::PortRecord;
use crate::sampler::{has_listener, pids_for_port, ListenerEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillSignal {
    Term,
    Kill,
}

impl KillSignal {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_uppercase().as_str() {
            "TERM" => Some(Self::Term),
            "KILL" => Some(Self::Kill),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Term => "TERM",
            Self::Kill => "KILL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillTarget {
    pub pid: Option<i32>,
    pub port: Option<u16>,
    /// None 表示用户给了不支持的信号；Matrix 第 1 条据此拒绝。
    pub signal: Option<KillSignal>,
    pub confirmed: bool,
}

impl KillTarget {
    pub fn new(
        pid: Option<i32>,
        port: Option<u16>,
        signal: Option<KillSignal>,
        confirmed: bool,
    ) -> Self {
        Self {
            pid,
            port,
            signal,
            confirmed,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KillContext<'a> {
    pub self_pid: i32,
    pub caller_uid: u32,
    pub records: &'a [PortRecord],
    /// pid 不在 records 里时，用一次只读取回的 uid；他人/系统端口不可见时仍能拒绝。
    pub resolved_uid: Option<u32>,
    /// 原始监听表（不按 SID 过滤）：歧义判断与权限检查必须看到隐藏的其他用户/系统进程。
    pub all_listeners: &'a [ListenerEntry],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KillDenyReason {
    NeedsConfirm,
    Pid1,
    /// Windows 独有：pid 0（System Idle）与 pid 4（System）。
    SystemProcess,
    SelfProcess,
    Permission,
    NotListening,
    Ambiguous,
    Mismatch,
    UnsupportedSignal,
}

impl KillDenyReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsConfirm => "needsConfirm",
            Self::Pid1 => "pid1",
            Self::SystemProcess => "systemProcess",
            Self::SelfProcess => "selfProcess",
            Self::Permission => "permission",
            Self::NotListening => "notListening",
            Self::Ambiguous => "ambiguous",
            Self::Mismatch => "mismatch",
            Self::UnsupportedSignal => "unsupportedSignal",
        }
    }

    /// CLI 退出码：参数 2；不在监听 4；守卫 5；歧义 6。
    pub fn exit_code(self) -> i32 {
        match self {
            Self::NeedsConfirm | Self::UnsupportedSignal => 2,
            Self::NotListening => 4,
            Self::Pid1
            | Self::SystemProcess
            | Self::SelfProcess
            | Self::Permission
            | Self::Mismatch => 5,
            Self::Ambiguous => 6,
        }
    }

    /// `ErrorDetail.code`，与 Swift CLI 对齐。
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Ambiguous => "ambiguous",
            Self::NotListening => "not-listening",
            Self::NeedsConfirm | Self::UnsupportedSignal => "bad-request",
            Self::Pid1
            | Self::SystemProcess
            | Self::SelfProcess
            | Self::Permission
            | Self::Mismatch => "forbidden",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillDecision {
    Allow { pid: i32, port: u16 },
    Deny(KillDenyReason),
}

impl KillDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow { .. })
    }
}

/// pid 0 / 1 / 4（System Idle、Windows 不使用的 pid 1、System）永远不可结束。
fn is_system_pid(pid: i32) -> bool {
    pid == 0 || pid == 1 || pid == 4
}

pub enum KillGuard {}

impl KillGuard {
    /// 采样时派生 canKill / reason，UI 不重算。
    pub fn derived_reason(
        pid: i32,
        uid: u32,
        self_pid: i32,
        caller_uid: u32,
    ) -> Option<KillDenyReason> {
        if pid == 1 {
            return Some(KillDenyReason::Pid1);
        }
        if pid == 0 || pid == 4 {
            return Some(KillDenyReason::SystemProcess);
        }
        if pid == self_pid {
            return Some(KillDenyReason::SelfProcess);
        }
        if uid != caller_uid {
            return Some(KillDenyReason::Permission);
        }
        None
    }

    /// 纯函数，无 I/O；判定矩阵自上而下，第一条命中即返回。
    pub fn decide(target: &KillTarget, context: &KillContext<'_>) -> KillDecision {
        // 1. 信号不在 TERM / KILL
        if target.signal.is_none() {
            return KillDecision::Deny(KillDenyReason::UnsupportedSignal);
        }
        // 2. 未二次确认
        if !target.confirmed {
            return KillDecision::Deny(KillDenyReason::NeedsConfirm);
        }
        // 3. 系统 pid（1、0、4）
        // 4. 自身
        if let Some(pid) = target.pid {
            if pid == 1 {
                return KillDecision::Deny(KillDenyReason::Pid1);
            }
            if pid == 0 || pid == 4 {
                return KillDecision::Deny(KillDenyReason::SystemProcess);
            }
            if pid == context.self_pid {
                return KillDecision::Deny(KillDenyReason::SelfProcess);
            }
        }
        // 5. uid：有 pid 时用采样记录或只读探测到的 uid；两者都拿不到但在原始监听表里
        //    出现过的 pid 无法证明属于当前用户，按 permission 拒绝（fail closed）。
        //    只给 port 时先看可见记录；完整的多 pid 判定在下方用原始监听表做。
        if let Some(pid) = target.pid {
            let record_uid = context
                .records
                .iter()
                .find(|record| record.pid == Some(pid))
                .map(|record| record.uid);
            if let Some(uid) = context.resolved_uid.or(record_uid) {
                if uid != context.caller_uid {
                    return KillDecision::Deny(KillDenyReason::Permission);
                }
            } else if has_listener(context.all_listeners, pid, None) {
                return KillDecision::Deny(KillDenyReason::Permission);
            }
        } else {
            let matching = context
                .records
                .iter()
                .filter(|record| Some(record.port) == target.port);
            if matching
                .into_iter()
                .any(|record| record.uid != context.caller_uid)
            {
                return KillDecision::Deny(KillDenyReason::Permission);
            }
        }

        if let (Some(pid), Some(port)) = (target.pid, target.port) {
            // 9. pid + port 必须指向原始监听表或可见记录中的同一条监听。
            //    原始监听表包含隐藏进程，因此隐藏 pid 只要权限检查通过也能匹配。
            if has_listener(context.all_listeners, pid, Some(port))
                || context
                    .records
                    .iter()
                    .any(|record| record.pid == Some(pid) && record.port == port)
            {
                return KillDecision::Allow { pid, port };
            }
            return KillDecision::Deny(KillDenyReason::Mismatch);
        }

        if let Some(pid) = target.pid {
            // 8. 只给 pid：必须在当前监听集合里
            if let Some(hit) = context
                .records
                .iter()
                .find(|record| record.pid == Some(pid))
            {
                return KillDecision::Allow {
                    pid: hit.pid.unwrap_or(pid),
                    port: hit.port,
                };
            }
            // 原始监听表里有、可见记录里没有：权限检查已在上面确认 resolved_uid 属于当前用户。
            if let Some(entry) = context
                .all_listeners
                .iter()
                .filter(|entry| entry.pid == pid)
                .min_by_key(|entry| entry.port)
            {
                return KillDecision::Allow {
                    pid,
                    port: entry.port,
                };
            }
            return KillDecision::Deny(KillDenyReason::NotListening);
        }

        let Some(port) = target.port else {
            return KillDecision::Deny(KillDenyReason::NotListening);
        };
        // 6/7. 只给 port：看原始监听表的全部 pid（其他用户、系统、读不到 token 的都算），
        //      不只看当前用户可见记录；同端口多 pid 一律拒绝。
        let pids = pids_for_port(context.all_listeners, port);
        if pids.is_empty() {
            return KillDecision::Deny(KillDenyReason::NotListening);
        }
        if pids.len() >= 2 {
            return KillDecision::Deny(KillDenyReason::Ambiguous);
        }
        let pid = pids[0];
        // 只给 port 时解析出的 pid 也必须过系统 pid / 自身检查。
        if pid == 1 {
            return KillDecision::Deny(KillDenyReason::Pid1);
        }
        if is_system_pid(pid) {
            return KillDecision::Deny(KillDenyReason::SystemProcess);
        }
        if pid == context.self_pid {
            return KillDecision::Deny(KillDenyReason::SelfProcess);
        }
        // 唯一 pid 也必须证明属于当前用户；隐藏 pid 靠只读探测的 resolved_uid。
        let record_uid = context
            .records
            .iter()
            .find(|record| record.pid == Some(pid))
            .map(|record| record.uid);
        match context.resolved_uid.or(record_uid) {
            Some(uid) if uid == context.caller_uid => KillDecision::Allow { pid, port },
            _ => KillDecision::Deny(KillDenyReason::Permission),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn target(pid: Option<i32>, port: Option<u16>) -> KillTarget {
        KillTarget::new(pid, port, Some(KillSignal::Term), true)
    }

    fn entries_for(records: &[PortRecord]) -> Vec<ListenerEntry> {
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

    fn decide_with(
        target: &KillTarget,
        records: &[PortRecord],
        all_listeners: &[ListenerEntry],
        resolved_uid: Option<u32>,
    ) -> KillDecision {
        let context = KillContext {
            self_pid: SELF_PID,
            caller_uid: CALLER_UID,
            records,
            resolved_uid,
            all_listeners,
        };
        KillGuard::decide(target, &context)
    }

    fn decide(
        target: &KillTarget,
        records: &[PortRecord],
        resolved_uid: Option<u32>,
    ) -> KillDecision {
        let entries = entries_for(records);
        decide_with(target, records, &entries, resolved_uid)
    }

    #[test]
    fn allows_own_listener_by_pid_port_or_pid() {
        let records = vec![record(3000, 1234, CALLER_UID)];
        assert_eq!(
            decide(&target(Some(1234), Some(3000)), &records, None),
            KillDecision::Allow {
                pid: 1234,
                port: 3000
            }
        );
        assert_eq!(
            decide(&target(Some(1234), None), &records, None),
            KillDecision::Allow {
                pid: 1234,
                port: 3000
            }
        );
        assert_eq!(
            decide(&target(None, Some(3000)), &records, None),
            KillDecision::Allow {
                pid: 1234,
                port: 3000
            }
        );
    }

    #[test]
    fn rejects_unsupported_signal_and_missing_confirm() {
        let records = vec![record(3000, 1234, CALLER_UID)];
        let no_signal = KillTarget::new(Some(1234), None, None, true);
        assert_eq!(
            decide(&no_signal, &records, None),
            KillDecision::Deny(KillDenyReason::UnsupportedSignal)
        );
        let unconfirmed = KillTarget::new(Some(1234), None, Some(KillSignal::Kill), false);
        assert_eq!(
            decide(&unconfirmed, &records, None),
            KillDecision::Deny(KillDenyReason::NeedsConfirm)
        );
        assert_eq!(KillDenyReason::UnsupportedSignal.exit_code(), 2);
        assert_eq!(KillDenyReason::NeedsConfirm.exit_code(), 2);
    }

    #[test]
    fn rejects_system_pids_0_1_4() {
        let records = vec![record(3000, 1234, CALLER_UID)];
        assert_eq!(
            decide(&target(Some(1), None), &records, None),
            KillDecision::Deny(KillDenyReason::Pid1)
        );
        assert_eq!(
            decide(&target(Some(0), None), &records, None),
            KillDecision::Deny(KillDenyReason::SystemProcess)
        );
        assert_eq!(
            decide(&target(Some(4), None), &records, None),
            KillDecision::Deny(KillDenyReason::SystemProcess)
        );
        assert_eq!(KillDenyReason::SystemProcess.exit_code(), 5);
        assert_eq!(KillDenyReason::SystemProcess.error_code(), "forbidden");
        // pid 1 的既有序号与退出码不变。
        assert_eq!(KillDenyReason::Pid1.as_str(), "pid1");
        assert_eq!(KillDenyReason::Pid1.exit_code(), 5);
    }

    #[test]
    fn rejects_self_process() {
        let records = vec![record(3000, SELF_PID, CALLER_UID)];
        assert_eq!(
            decide(&target(Some(SELF_PID), None), &records, None),
            KillDecision::Deny(KillDenyReason::SelfProcess)
        );
        // 只给 port 时解析出的 pid 是自身也拒绝。
        assert_eq!(
            decide(&target(None, Some(3000)), &records, None),
            KillDecision::Deny(KillDenyReason::SelfProcess)
        );
    }

    #[test]
    fn rejects_other_uid_from_record_or_probe() {
        let records = vec![record(3000, 4321, 2000)];
        assert_eq!(
            decide(&target(Some(4321), None), &records, None),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        assert_eq!(
            decide(&target(None, Some(3000)), &records, None),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        // 不在可见集合里的 pid 用只读探测到的 uid 拒绝。
        assert_eq!(
            decide(&target(Some(7777), None), &records, Some(2000)),
            KillDecision::Deny(KillDenyReason::Permission)
        );
    }

    #[test]
    fn rejects_not_listening_and_mismatch() {
        let records = vec![record(3000, 1234, CALLER_UID)];
        assert_eq!(
            decide(&target(Some(1234), Some(4000)), &records, None),
            KillDecision::Deny(KillDenyReason::Mismatch)
        );
        assert_eq!(
            decide(&target(Some(4321), Some(3000)), &records, None),
            KillDecision::Deny(KillDenyReason::Mismatch)
        );
        assert_eq!(
            decide(&target(Some(4321), None), &records, None),
            KillDecision::Deny(KillDenyReason::NotListening)
        );
        assert_eq!(
            decide(&target(None, Some(4000)), &records, None),
            KillDecision::Deny(KillDenyReason::NotListening)
        );
        assert_eq!(
            decide(
                &KillTarget::new(None, None, Some(KillSignal::Term), true),
                &records,
                None
            ),
            KillDecision::Deny(KillDenyReason::NotListening)
        );
    }

    #[test]
    fn rejects_ambiguous_port_with_multiple_pids() {
        let records = vec![
            record(3000, 1234, CALLER_UID),
            record(3000, 5678, CALLER_UID),
        ];
        assert_eq!(
            decide(&target(None, Some(3000)), &records, None),
            KillDecision::Deny(KillDenyReason::Ambiguous)
        );
        assert_eq!(KillDenyReason::Ambiguous.exit_code(), 6);
        assert_eq!(KillDenyReason::Ambiguous.error_code(), "ambiguous");
        // 同一个 pid 的 v4/v6 合并后只算一条，不算歧义。
        let merged = vec![record(3000, 1234, CALLER_UID)];
        assert!(decide(&target(None, Some(3000)), &merged, None).is_allowed());
    }

    #[test]
    fn port_only_resolved_system_pid_is_rejected() {
        let records = vec![record(3000, 4, CALLER_UID)];
        assert_eq!(
            decide(&target(None, Some(3000)), &records, None),
            KillDecision::Deny(KillDenyReason::SystemProcess)
        );
    }

    #[test]
    fn derived_reason_covers_windows_system_pids_and_self() {
        assert_eq!(
            KillGuard::derived_reason(1, CALLER_UID, SELF_PID, CALLER_UID),
            Some(KillDenyReason::Pid1)
        );
        assert_eq!(
            KillGuard::derived_reason(0, CALLER_UID, SELF_PID, CALLER_UID),
            Some(KillDenyReason::SystemProcess)
        );
        assert_eq!(
            KillGuard::derived_reason(4, CALLER_UID, SELF_PID, CALLER_UID),
            Some(KillDenyReason::SystemProcess)
        );
        assert_eq!(
            KillGuard::derived_reason(SELF_PID, CALLER_UID, SELF_PID, CALLER_UID),
            Some(KillDenyReason::SelfProcess)
        );
        assert_eq!(
            KillGuard::derived_reason(1234, 2000, SELF_PID, CALLER_UID),
            Some(KillDenyReason::Permission)
        );
        assert_eq!(
            KillGuard::derived_reason(1234, CALLER_UID, SELF_PID, CALLER_UID),
            None
        );
    }

    #[test]
    fn port_only_counts_hidden_pids_as_ambiguous() {
        let records = vec![record(3000, 1234, CALLER_UID)];
        let all = vec![
            ListenerEntry {
                pid: 1234,
                port: 3000,
            },
            ListenerEntry {
                pid: 7777,
                port: 3000,
            },
        ];
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &all, None),
            KillDecision::Deny(KillDenyReason::Ambiguous)
        );
        // 显式 pid+port 仍然只针对目标 pid。
        assert_eq!(
            decide_with(&target(Some(1234), Some(3000)), &records, &all, None),
            KillDecision::Allow {
                pid: 1234,
                port: 3000
            }
        );
    }

    #[test]
    fn port_only_hidden_single_pid_requires_current_uid() {
        let records: Vec<PortRecord> = vec![];
        let all = vec![ListenerEntry {
            pid: 7777,
            port: 3000,
        }];
        // 读不到 uid：不能证明属于当前用户，拒绝。
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &all, None),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        // 探测到是其他用户：拒绝。
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &all, Some(2000)),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        // 探测到属于当前用户：允许。
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &all, Some(CALLER_UID)),
            KillDecision::Allow {
                pid: 7777,
                port: 3000
            }
        );
    }

    #[test]
    fn port_only_hidden_system_pid_is_rejected() {
        let records: Vec<PortRecord> = vec![];
        let all = vec![ListenerEntry { pid: 4, port: 3000 }];
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &all, None),
            KillDecision::Deny(KillDenyReason::SystemProcess)
        );
        let pid1 = vec![ListenerEntry { pid: 1, port: 3000 }];
        assert_eq!(
            decide_with(&target(None, Some(3000)), &records, &pid1, None),
            KillDecision::Deny(KillDenyReason::Pid1)
        );
    }

    #[test]
    fn pid_in_raw_table_without_readable_uid_is_permission() {
        let records: Vec<PortRecord> = vec![];
        let all = vec![ListenerEntry {
            pid: 7777,
            port: 3000,
        }];
        assert_eq!(
            decide_with(&target(Some(7777), Some(3000)), &records, &all, None),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        assert_eq!(
            decide_with(&target(Some(7777), None), &records, &all, None),
            KillDecision::Deny(KillDenyReason::Permission)
        );
        // 探测到属于当前用户时可结束隐藏记录并解析出端口。
        assert_eq!(
            decide_with(&target(Some(7777), None), &records, &all, Some(CALLER_UID)),
            KillDecision::Allow {
                pid: 7777,
                port: 3000
            }
        );
    }

    #[test]
    fn pid_port_match_uses_raw_listener_table() {
        // 可见记录里没有、原始监听表里有的 pid+port 能匹配；
        // 权限由 resolved_uid 决定。
        let records: Vec<PortRecord> = vec![];
        let all = vec![ListenerEntry {
            pid: 7777,
            port: 3000,
        }];
        assert_eq!(
            decide_with(
                &target(Some(7777), Some(3000)),
                &records,
                &all,
                Some(CALLER_UID)
            ),
            KillDecision::Allow {
                pid: 7777,
                port: 3000
            }
        );
        assert_eq!(
            decide_with(
                &target(Some(7777), Some(4000)),
                &records,
                &all,
                Some(CALLER_UID)
            ),
            KillDecision::Deny(KillDenyReason::Mismatch)
        );
    }
}
