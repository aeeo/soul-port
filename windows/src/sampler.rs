//! 全机 TCP 监听采样：`GetExtendedTcpTable` + 进程 token SID 可见性过滤。
//!
//! 可见范围与 macOS 一致：只显示当前用户自己的进程。其余监听进程不伪造行：
//! - 打不开进程 / 读不到 token：计入 `unavailable` 的 `permission`；
//! - 读得到 token 但 SID 不是当前用户：计入 `unavailable` 的 `other-user`。
//! 两条聚合在 `Report` 里只报数量。

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::grouping;
use crate::guard::KillGuard;
use crate::model::PortRecord;
use crate::win;
use crate::win::tcp::RawListener;
use crate::win::{ProcessMeta, Sid};

#[derive(Clone)]
pub struct SampleResult {
    pub records: Vec<PortRecord>,
    pub unreadable_pids: usize,
    pub other_user_pids: usize,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

impl SampleResult {
    fn failed(started: Instant, message: String) -> Self {
        Self {
            records: Vec::new(),
            unreadable_pids: 0,
            other_user_pids: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            error: Some(message),
        }
    }
}

pub struct SamplingIdentity {
    pub sid: Sid,
    pub sid_text: String,
    pub uid: u32,
}

impl SamplingIdentity {
    pub fn current() -> Result<Self, String> {
        let sid = win::current_user_sid()?;
        let uid = sid.hash32();
        let sid_text = sid.to_string_lossy();
        Ok(Self { sid, sid_text, uid })
    }
}

/// 原始监听表里的一行（pid + 端口），不按 SID 过滤。
///
/// 只用于 kill 的守卫、歧义判断与 verified 重采样；列表 / GUI / JSON 仍只使用
/// 当前用户 SID 的可见记录（`SampleResult.records`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListenerEntry {
    pub pid: i32,
    pub port: u16,
}

/// 全系统 TCP 监听（含其他用户、系统进程与读不到 token 的进程）。
pub fn raw_listener_entries() -> Result<Vec<ListenerEntry>, String> {
    let raw = win::tcp::listeners()?;
    Ok(entries_from_raw(&raw))
}

fn entries_from_raw(raw: &[RawListener]) -> Vec<ListenerEntry> {
    let mut entries: Vec<ListenerEntry> = raw
        .iter()
        .filter(|row| row.pid > 0)
        .map(|row| ListenerEntry {
            pid: row.pid as i32,
            port: row.port,
        })
        .collect();
    entries.sort_unstable();
    entries.dedup();
    entries
}

/// 某端口上所有监听 pid（去重、升序），不区分用户。
pub fn pids_for_port(entries: &[ListenerEntry], port: u16) -> Vec<i32> {
    let mut pids: Vec<i32> = entries
        .iter()
        .filter(|entry| entry.port == port)
        .map(|entry| entry.pid)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// 原始监听表里是否有这个 pid（可限定端口）。
pub fn has_listener(entries: &[ListenerEntry], pid: i32, port: Option<u16>) -> bool {
    entries
        .iter()
        .any(|entry| entry.pid == pid && port.is_none_or(|port| entry.port == port))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    Current,
    OtherUser,
    Unreadable,
}

/// 全机采样一次。读不到的 pid 只计入聚合数，不伪造行。
pub fn sample() -> SampleResult {
    let started = Instant::now();
    let identity = match SamplingIdentity::current() {
        Ok(identity) => identity,
        Err(err) => return SampleResult::failed(started, format!("读取当前用户 SID 失败：{err}")),
    };
    let raw = match win::tcp::listeners() {
        Ok(raw) => raw,
        Err(err) => return SampleResult::failed(started, format!("读取监听端口失败：{err}")),
    };
    sample_from(&raw, &identity, std::process::id() as i32, started)
}

/// 把 `GetExtendedTcpTable` 的原始行过滤成可见记录；供真实采样与纯函数测试共用。
fn sample_from(
    raw: &[RawListener],
    identity: &SamplingIdentity,
    self_pid: i32,
    started: Instant,
) -> SampleResult {
    let mut owners: HashMap<u32, Ownership> = HashMap::new();
    let mut metas: HashMap<u32, ProcessMeta> = HashMap::new();
    let mut seen_pids: HashSet<u32> = HashSet::new();
    for row in raw {
        if row.pid == 0 || !seen_pids.insert(row.pid) {
            continue;
        }
        match win::process_sid(row.pid) {
            Ok(sid) if sid.equals(&identity.sid) => {
                owners.insert(row.pid, Ownership::Current);
                metas.insert(row.pid, win::process_meta(row.pid));
            }
            Ok(_) => {
                owners.insert(row.pid, Ownership::OtherUser);
            }
            Err(_) => {
                owners.insert(row.pid, Ownership::Unreadable);
            }
        }
    }

    let records = build_records(
        raw,
        &owners,
        &metas,
        identity.uid,
        &identity.sid_text,
        self_pid,
    );
    let (unreadable_pids, other_user_pids) = count_hidden(&owners);
    SampleResult {
        records,
        unreadable_pids,
        other_user_pids,
        elapsed_ms: started.elapsed().as_millis() as u64,
        error: None,
    }
}

fn count_hidden(owners: &HashMap<u32, Ownership>) -> (usize, usize) {
    let unreadable = owners
        .values()
        .filter(|owner| **owner == Ownership::Unreadable)
        .count();
    let other = owners
        .values()
        .filter(|owner| **owner == Ownership::OtherUser)
        .count();
    (unreadable, other)
}

/// 去重、合并 v4/v6、算 canKill/reason/groupKey；不碰系统。
fn build_records(
    raw: &[RawListener],
    owners: &HashMap<u32, Ownership>,
    metas: &HashMap<u32, ProcessMeta>,
    caller_uid: u32,
    caller_sid: &str,
    self_pid: i32,
) -> Vec<PortRecord> {
    let mut records: Vec<PortRecord> = Vec::new();
    // 只把「同 pid 同端口的 v4 + v6」合成一条；同 family 的另一条绑定保留成独立行。
    let mut pair_index: HashMap<String, usize> = HashMap::new();
    let mut seen_exact: HashSet<String> = HashSet::new();

    for row in raw {
        if row.pid == 0 {
            continue;
        }
        if owners.get(&row.pid).copied() != Some(Ownership::Current) {
            continue;
        }
        let pid = row.pid as i32;
        let family = row.family.as_str();
        let exact = format!("{}:{}:{}:{}", pid, row.port, family, row.address);
        if seen_exact.contains(&exact) {
            continue;
        }
        let pair_key = format!("{}:{}", pid, row.port);

        if let Some(&existing_index) = pair_index.get(&pair_key) {
            if records[existing_index].family != family {
                let prefer_new = records[existing_index].family == "ipv6" && family == "ipv4";
                let existing = &mut records[existing_index];
                if prefer_new {
                    existing.family = family.to_string();
                    existing.address = row.address.clone();
                }
                existing.also_ipv6 = true;
                seen_exact.insert(exact);
                continue;
            }
        }

        let meta = metas.get(&row.pid).cloned().unwrap_or_default();
        let reason = KillGuard::derived_reason(pid, caller_uid, self_pid, caller_uid);
        let group_key = grouping::key(meta.cwd.as_deref(), meta.executable.as_deref());
        let record = PortRecord {
            port: row.port,
            protocol: "tcp".to_string(),
            family: family.to_string(),
            address: row.address.clone(),
            also_ipv6: false,
            pid: Some(pid),
            process: meta.name.clone(),
            executable: meta.executable.clone(),
            cwd: meta.cwd.clone(),
            command_line: meta.command_line.clone(),
            uid: caller_uid,
            sid: Some(caller_sid.to_string()),
            can_kill: reason.is_none(),
            reason: reason.map(|reason| reason.as_str().to_string()),
            group_key: Some(group_key),
        };
        records.push(record);
        seen_exact.insert(exact);
        pair_index.entry(pair_key).or_insert(records.len() - 1);
    }

    records.sort_by(|lhs, rhs| {
        lhs.port
            .cmp(&rhs.port)
            .then_with(|| lhs.pid.unwrap_or(0).cmp(&rhs.pid.unwrap_or(0)))
            .then_with(|| lhs.family.cmp(&rhs.family))
            .then_with(|| lhs.address.cmp(&rhs.address))
    });
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::tcp::Family;

    const CALLER_UID: u32 = 1000;
    const CALLER_SID: &str = "S-1-5-21-1-2-3-1001";
    const SELF_PID: i32 = 9999;

    fn raw(pid: u32, port: u16, family: Family, address: &str) -> RawListener {
        RawListener {
            pid,
            family,
            address: address.to_string(),
            port,
        }
    }

    fn meta(
        cwd: Option<&str>,
        executable: Option<&str>,
        command_line: Option<&str>,
    ) -> ProcessMeta {
        ProcessMeta {
            name: executable
                .and_then(|path| path.rsplit(['\\', '/']).next())
                .map(str::to_string),
            executable: executable.map(str::to_string),
            cwd: cwd.map(str::to_string),
            command_line: command_line.map(str::to_string),
        }
    }

    fn maps(pids: &[u32]) -> (HashMap<u32, Ownership>, HashMap<u32, ProcessMeta>) {
        let mut owners = HashMap::new();
        let mut metas = HashMap::new();
        for pid in pids {
            owners.insert(*pid, Ownership::Current);
            metas.insert(*pid, meta(None, None, None));
        }
        (owners, metas)
    }

    #[test]
    fn merges_v4_v6_same_pid_and_port_preferring_ipv4() {
        let (owners, metas) = maps(&[10]);
        let rows = vec![
            raw(10, 3000, Family::V6, "::1"),
            raw(10, 3000, Family::V4, "127.0.0.1"),
            raw(10, 3000, Family::V4, "0.0.0.0"),
            raw(10, 3000, Family::V4, "127.0.0.1"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        assert_eq!(
            records.len(),
            2,
            "v4+v6 合并一条，同 family 另一绑定保留：{records:?}"
        );
        let merged = records
            .iter()
            .find(|record| record.address == "127.0.0.1")
            .unwrap();
        assert_eq!(merged.family, "ipv4");
        assert!(merged.also_ipv6);
        let other = records
            .iter()
            .find(|record| record.address == "0.0.0.0")
            .unwrap();
        assert!(!other.also_ipv6);
        assert!(records.iter().all(|record| record.can_kill));
    }

    #[test]
    fn keeps_same_family_distinct_bindings() {
        let (owners, metas) = maps(&[10]);
        let rows = vec![
            raw(10, 3000, Family::V4, "127.0.0.1"),
            raw(10, 3000, Family::V4, "0.0.0.0"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|record| !record.also_ipv6));
    }

    #[test]
    fn hides_other_users_and_counts_unreadable() {
        let mut owners = HashMap::new();
        owners.insert(10, Ownership::Current);
        owners.insert(20, Ownership::OtherUser);
        owners.insert(30, Ownership::Unreadable);
        let mut metas = HashMap::new();
        metas.insert(
            10,
            meta(
                Some("C:\\work"),
                Some("C:\\node\\node.exe"),
                Some("node server.js"),
            ),
        );

        let rows = vec![
            raw(10, 3000, Family::V4, "127.0.0.1"),
            raw(20, 4000, Family::V4, "127.0.0.1"),
            raw(30, 5000, Family::V4, "127.0.0.1"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].pid, Some(10));
        assert_eq!(records[0].cwd.as_deref(), Some("C:\\work"));
        assert_eq!(records[0].process.as_deref(), Some("node.exe"));
        assert_eq!(records[0].group_key.as_deref(), Some("C:\\work"));
        assert_eq!(records[0].sid.as_deref(), Some(CALLER_SID));
        assert_eq!(records[0].uid, CALLER_UID);
        assert_eq!(count_hidden(&owners), (1, 1));
    }

    #[test]
    fn group_key_falls_back_to_executable_parent_and_unknown() {
        let (owners, mut metas) = maps(&[10, 11, 12]);
        metas.insert(
            10,
            meta(Some("C:\\"), Some("C:\\Program Files\\x\\a.exe"), None),
        );
        metas.insert(11, meta(None, Some("C:\\tools\\b.exe"), None));
        metas.insert(12, meta(None, None, None));
        let rows = vec![
            raw(10, 3000, Family::V4, "127.0.0.1"),
            raw(11, 3001, Family::V4, "127.0.0.1"),
            raw(12, 3002, Family::V4, "127.0.0.1"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        assert_eq!(
            records[0].group_key.as_deref(),
            Some("C:\\Program Files\\x")
        );
        assert_eq!(records[1].group_key.as_deref(), Some("C:\\tools"));
        assert_eq!(records[2].group_key.as_deref(), Some("unknown"));
    }

    #[test]
    fn marks_self_and_system_pids_cannot_kill() {
        let (owners, metas) = maps(&[9999, 4, 1, 0, 10]);
        let rows = vec![
            raw(9999, 3000, Family::V4, "127.0.0.1"),
            raw(4, 3001, Family::V4, "127.0.0.1"),
            raw(1, 3002, Family::V4, "127.0.0.1"),
            raw(10, 3003, Family::V4, "127.0.0.1"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        let by_port = |port: u16| records.iter().find(|record| record.port == port).unwrap();
        assert!(!by_port(3000).can_kill);
        assert_eq!(by_port(3000).reason.as_deref(), Some("selfProcess"));
        assert!(!by_port(3001).can_kill);
        assert_eq!(by_port(3001).reason.as_deref(), Some("systemProcess"));
        assert!(!by_port(3002).can_kill);
        assert_eq!(by_port(3002).reason.as_deref(), Some("pid1"));
        assert!(by_port(3003).can_kill);
        assert_eq!(by_port(3003).reason, None);
    }

    #[test]
    fn skips_duplicate_exact_rows_and_sorts_like_swift() {
        let (owners, metas) = maps(&[10, 11]);
        let rows = vec![
            raw(11, 3000, Family::V4, "127.0.0.1"),
            raw(10, 3000, Family::V4, "0.0.0.0"),
            raw(10, 3000, Family::V4, "0.0.0.0"),
            raw(11, 2000, Family::V4, "127.0.0.1"),
        ];
        let records = build_records(&rows, &owners, &metas, CALLER_UID, CALLER_SID, SELF_PID);
        let summary: Vec<(u16, Option<i32>)> = records
            .iter()
            .map(|record| (record.port, record.pid))
            .collect();
        assert_eq!(
            summary,
            vec![(2000, Some(11)), (3000, Some(10)), (3000, Some(11))]
        );
    }
}
