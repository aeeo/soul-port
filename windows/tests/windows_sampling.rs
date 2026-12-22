//! 真实 Windows 采样与结束进程测试：用临时 Node 监听进程，不触碰真实用户进程。

mod common;

use std::net::TcpListener;
use std::time::Duration;

use common::{same_path, temp_dir, wait_until, NodeListener};
use soul_port_core::guard::{KillDecision, KillDenyReason, KillSignal, KillTarget};
use soul_port_core::kill;
use soul_port_core::model::PortRecord;
use soul_port_core::report;
use soul_port_core::sampler;

fn find_record(port: u16, pid: i32) -> Option<PortRecord> {
    sampler::sample()
        .records
        .into_iter()
        .find(|record| record.port == port && record.pid == Some(pid))
}

fn wait_for_record(port: u16, pid: i32) -> Option<PortRecord> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if let Some(record) = find_record(port, pid) {
            return Some(record);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[test]
fn sample_marks_own_listener_self_process_and_visible_scope() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑定 IPv4 临时端口失败");
    let port = listener.local_addr().unwrap().port();
    let self_pid = std::process::id() as i32;
    let record = wait_until(Duration::from_secs(5), || {
        find_record(port, self_pid).is_some()
    });
    assert!(record, "真实采样没有看到测试进程自己的监听");
    let record = find_record(port, self_pid).unwrap();
    assert_eq!(record.protocol, "tcp");
    assert_eq!(record.family, "ipv4");
    assert_eq!(record.address, "127.0.0.1");
    assert!(!record.can_kill, "自身进程不可结束");
    assert_eq!(record.reason.as_deref(), Some("selfProcess"));
    assert!(record.process.is_some());
    assert!(record.executable.is_some());
    assert!(
        record.command_line.is_some(),
        "应能读到测试进程自己的命令行"
    );
    assert!(record.cwd.is_some(), "应能从 PEB 读到测试进程的 cwd");
    let sample = sampler::sample();
    let host = report::host();
    assert!(host.sid.is_some());
    assert!(sample
        .records
        .iter()
        .all(|record| record.sid == host.sid && record.uid == host.uid));
    assert!(sample
        .records
        .iter()
        .all(|record| !matches!(record.pid, Some(0) | Some(4))));
    assert!(sample.error.is_none());
    assert!(!sample.records.is_empty());

    // IPv6 单独绑定；如果系统禁用 IPv6 就跳过。
    if let Ok(v6) = TcpListener::bind("[::1]:0") {
        let v6_port = v6.local_addr().unwrap().port();
        let seen = wait_until(Duration::from_secs(5), || {
            find_record(v6_port, self_pid).is_some()
        });
        assert!(seen, "真实采样没有看到 IPv6 监听");
        let record = find_record(v6_port, self_pid).unwrap();
        assert_eq!(record.family, "ipv6");
        assert_eq!(record.address, "::1");
        drop(v6);
    }
}

#[test]
fn sample_reads_cwd_of_child_process() {
    let dir = temp_dir("cwd");
    let listener = NodeListener::spawn("127.0.0.1", Some(&dir));
    let record = wait_for_record(listener.port, listener.pid).expect("没有发现 Node 监听");
    let cwd = record.cwd.as_deref().expect("没有读到 Node 的 cwd");
    assert!(
        same_path(cwd, dir.to_str().unwrap()),
        "cwd={cwd} dir={}",
        dir.display()
    );
    assert!(record
        .process
        .as_deref()
        .unwrap()
        .eq_ignore_ascii_case("node.exe"));
    assert!(record.can_kill);
    assert_eq!(record.reason, None);
    assert!(record.group_key.is_some());
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn real_terminate_kills_child_and_verifies_port_gone() {
    let listener = NodeListener::spawn("127.0.0.1", None);
    let record = wait_for_record(listener.port, listener.pid).expect("没有发现 Node 监听");
    assert!(record.can_kill);
    let self_pid = std::process::id() as i32;
    let target = KillTarget::new(
        Some(listener.pid),
        Some(listener.port),
        Some(KillSignal::Term),
        true,
    );

    // pid+port 不匹配：拒绝且不杀。
    let mismatch = KillTarget::new(
        Some(listener.pid),
        Some(record.port.wrapping_add(1)),
        Some(KillSignal::Term),
        true,
    );
    let outcome = kill::execute_default(&mismatch, self_pid);
    assert!(matches!(
        outcome.decision,
        KillDecision::Deny(KillDenyReason::Mismatch)
    ));
    assert!(!outcome.killed);
    let mut child = listener;
    assert!(
        child.child.try_wait().expect("try_wait").is_none(),
        "不匹配时不应杀进程"
    );

    // 兼容参数 TERM 仍然是强制结束；killed + verified。
    let outcome = kill::execute_default(&target, self_pid);
    assert!(
        matches!(outcome.decision, KillDecision::Allow { .. }),
        "decision={:?}",
        outcome.decision
    );
    assert!(outcome.killed, "message={:?}", outcome.message);
    assert!(outcome.verified, "message={:?}", outcome.message);
    assert!(outcome.sampling_error.is_none());
    let status = child.child.wait().expect("等待子进程退出失败");
    assert!(!status.success() || status.code().is_some());
    let still_there = wait_until(Duration::from_secs(2), || {
        sampler::sample()
            .records
            .iter()
            .any(|record| record.port == child.port)
    });
    assert!(!still_there, "端口必须从采样中消失");
}

#[test]
fn kill_signal_kill_is_compatible_and_still_force_terminates() {
    let listener = NodeListener::spawn("127.0.0.1", None);
    let record = wait_for_record(listener.port, listener.pid).expect("没有发现 Node 监听");
    assert!(record.can_kill);
    let self_pid = std::process::id() as i32;
    let target = KillTarget::new(Some(listener.pid), None, Some(KillSignal::Kill), true);
    let outcome = kill::execute_default(&target, self_pid);
    assert!(matches!(outcome.decision, KillDecision::Allow { .. }));
    assert!(
        outcome.killed && outcome.verified,
        "message={:?}",
        outcome.message
    );
}

#[test]
fn port_only_with_two_pids_is_ambiguous() {
    let port = common::free_port();
    let mut first = NodeListener::spawn_on("127.0.0.1", port);
    let mut second = NodeListener::spawn_on("::1", port);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut both = Vec::new();
    while std::time::Instant::now() < deadline {
        let records = sampler::sample().records;
        both = records
            .into_iter()
            .filter(|record| record.port == port)
            .collect();
        let pids: std::collections::BTreeSet<i32> =
            both.iter().filter_map(|record| record.pid).collect();
        if pids.len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let pids: std::collections::BTreeSet<i32> =
        both.iter().filter_map(|record| record.pid).collect();
    assert!(
        pids.len() >= 2,
        "同端口 v4/v6 双进程监听应成立，实际 {both:?}"
    );

    let self_pid = std::process::id() as i32;
    let port_target = KillTarget::new(None, Some(port), Some(KillSignal::Term), true);
    let outcome = kill::execute_default(&port_target, self_pid);
    assert!(matches!(
        outcome.decision,
        KillDecision::Deny(KillDenyReason::Ambiguous)
    ));
    assert!(!outcome.killed);
    assert!(matches!(first.child.try_wait().unwrap(), None));
    assert!(matches!(second.child.try_wait().unwrap(), None));

    let pid_target = KillTarget::new(Some(first.pid), Some(port), Some(KillSignal::Term), true);
    let outcome = kill::execute_default(&pid_target, self_pid);
    assert!(
        matches!(outcome.decision, KillDecision::Allow { .. }),
        "decision={:?}",
        outcome.decision
    );
    assert!(outcome.killed, "message={:?}", outcome.message);
    assert!(
        !outcome.verified,
        "同端口仍有另一个 pid 监听时 verified 必须为 false"
    );

    // 再结束剩下的那个 pid；端口彻底消失后 verified 才为 true。
    let second_target = KillTarget::new(Some(second.pid), Some(port), Some(KillSignal::Term), true);
    let outcome = kill::execute_default(&second_target, self_pid);
    assert!(matches!(outcome.decision, KillDecision::Allow { .. }));
    assert!(
        outcome.killed && outcome.verified,
        "message={:?}",
        outcome.message
    );
}
