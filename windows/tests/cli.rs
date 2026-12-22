//! CLI 黑盒测试：真实运行 `soul-port-cli.exe`，验证退出码、JSON、守卫与强杀。

mod common;

use std::process::Command;
use std::time::Duration;

use common::{free_port, wait_until, NodeListener};

const CLI: &str = env!("CARGO_BIN_EXE_soul-port-cli");

fn run(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(CLI)
        .args(args)
        .output()
        .expect("启动 soul-port-cli 失败");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn run_json(args: &[&str]) -> (i32, serde_json::Value, String) {
    let (code, stdout, stderr) = run(args);
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!("stdout 不是 JSON（exit={code}）：{err}\nstdout={stdout}\nstderr={stderr}")
    });
    (code, value, stderr)
}

#[test]
fn version_and_usage() {
    let (code, stdout, stderr) = run(&["--version"]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), env!("CARGO_PKG_VERSION"));
    assert!(stderr.is_empty());

    let (code, stdout, _stderr) = run(&[]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty(), "用法不应写 stdout");
}

#[test]
fn list_json_shape_and_stdout_purity() {
    let (code, value, stderr) = run_json(&["list", "--json"]);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(stderr.is_empty(), "stderr={stderr}");
    assert_eq!(value["version"], 1);
    assert!(value["sampledMs"].is_u64() || value["sampledMs"].is_i64());
    assert!(value["generatedAt"].as_str().unwrap().ends_with('Z'));
    assert!(value["host"]["user"].is_string());
    assert!(value["host"]["uid"].is_u64() || value["host"]["uid"].is_i64());
    assert!(value["host"]["sid"].is_string());
    assert!(value["ports"].is_array());
    assert!(value["groups"].is_array());
    assert!(value["unavailable"].is_array());
    for record in value["ports"].as_array().unwrap() {
        for key in [
            "port",
            "protocol",
            "family",
            "address",
            "alsoIPv6",
            "pid",
            "process",
            "executable",
            "cwd",
            "commandLine",
            "uid",
            "sid",
            "canKill",
            "reason",
            "groupKey",
        ] {
            assert!(
                record.get(key).is_some(),
                "ports[] 缺少字段 {key}：{record}"
            );
        }
    }
    // 没有任何可见行时 groups 也必须是数组。
    assert!(value["unavailable"].as_array().unwrap().iter().all(|item| {
        item.get("scope").is_some() && item.get("count").is_some() && item.get("reason").is_some()
    }));
}

#[test]
fn find_hit_and_miss_exit_codes() {
    let unused = free_port();
    let (code, value, _stderr) = run_json(&["find", &unused.to_string(), "--json"]);
    assert_eq!(code, 4);
    assert_eq!(value["version"], 1);
    assert_eq!(value["matches"], serde_json::json!([]));

    let listener = NodeListener::spawn("127.0.0.1", None);
    let visible = wait_until(Duration::from_secs(10), || {
        let (code, value, _) = run_json(&["find", &listener.port.to_string(), "--json"]);
        code == 0
            && value["matches"]
                .as_array()
                .is_some_and(|matches| !matches.is_empty())
    });
    assert!(
        visible,
        "CLI find 没有看到 Node 监听端口 {}（pid {}）",
        listener.port, listener.pid
    );
    let (code, value, _) = run_json(&["find", &listener.port.to_string(), "--json"]);
    assert_eq!(code, 0);
    let matches = value["matches"].as_array().unwrap();
    assert!(matches.iter().any(|record| record["pid"] == listener.pid));

    // find 不接受非数字端口。
    let (code, _stdout, stderr) = run(&["find", "abc"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("端口"));
}

#[test]
fn kill_guard_exit_codes_and_strong_kill() {
    let mut listener = NodeListener::spawn("127.0.0.1", None);
    let port = listener.port.to_string();
    let pid = listener.pid.to_string();
    let visible = wait_until(Duration::from_secs(10), || {
        let (code, _value, _) = run_json(&["find", &port, "--json"]);
        code == 0
    });
    assert!(visible, "CLI find 没有看到 Node 监听");

    // 未二次确认 → 2 needsConfirm
    let (code, value, _) = run_json(&["kill", "--pid", &pid, "--signal", "TERM", "--json"]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["reason"], "needsConfirm");

    // 不支持的信号 → 2 unsupportedSignal
    let (code, value, _) = run_json(&["kill", "--pid", &pid, "--signal", "HUP", "--yes", "--json"]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["reason"], "unsupportedSignal");

    // 系统 pid：1 → pid1，4 → systemProcess，均退出 5
    let (code, value, _) = run_json(&["kill", "--pid", "1", "--yes", "--json"]);
    assert_eq!(code, 5);
    assert_eq!(value["error"]["reason"], "pid1");
    assert_eq!(value["error"]["code"], "forbidden");
    let (code, value, _) = run_json(&["kill", "--pid", "4", "--yes", "--json"]);
    assert_eq!(code, 5);
    assert_eq!(value["error"]["reason"], "systemProcess");

    // pid+port 不匹配 → 5 mismatch，进程仍在
    let other_port = free_port();
    let (code, value, _) = run_json(&[
        "kill",
        "--pid",
        &pid,
        "--port",
        &other_port.to_string(),
        "--yes",
        "--json",
    ]);
    assert_eq!(code, 5);
    assert_eq!(value["error"]["reason"], "mismatch");
    assert!(
        listener.child.try_wait().expect("try_wait").is_none(),
        "不匹配不应杀进程"
    );

    // 不在监听 → 4 notListening
    let (code, value, _) =
        run_json(&["kill", "--port", &other_port.to_string(), "--yes", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(value["error"]["reason"], "notListening");

    // 兼容参数 KILL：实际强制结束，killed+verified
    let (code, value, _) =
        run_json(&["kill", "--pid", &pid, "--signal", "KILL", "--yes", "--json"]);
    assert_eq!(code, 0, "value={value}");
    assert_eq!(value["killed"], true);
    assert_eq!(value["verified"], true);
    assert_eq!(value["pid"], listener.pid);
    assert_eq!(value["port"], listener.port);
    assert_eq!(value["signal"], "KILL");
    assert_eq!(value["version"], 1);
    assert!(value["at"].as_str().unwrap().ends_with('Z'));

    let gone = wait_until(Duration::from_secs(3), || {
        let (code, _value, _) = run_json(&["find", &port, "--json"]);
        code == 4
    });
    assert!(gone, "终止后端口应不再出现在 find");
}

#[test]
fn ambiguous_port_kill_from_cli() {
    let port = free_port();
    let first = NodeListener::spawn_on("127.0.0.1", port);
    let second = NodeListener::spawn_on("::1", port);
    let port_text = port.to_string();
    let ready = wait_until(Duration::from_secs(10), || {
        let (code, value, _) = run_json(&["find", &port_text, "--json"]);
        if code != 0 {
            return false;
        }
        let pids: std::collections::BTreeSet<i64> = value["matches"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|record| record["pid"].as_i64())
            .collect();
        pids.len() >= 2
    });
    assert!(ready, "同端口两个进程的监听没有同时出现");
    let (code, value, _) = run_json(&[
        "kill", "--port", &port_text, "--signal", "TERM", "--yes", "--json",
    ]);
    assert_eq!(code, 6, "value={value}");
    assert_eq!(value["error"]["reason"], "ambiguous");
    let pids = value["error"]["pids"]
        .as_array()
        .expect("歧义错误应带 pids");
    assert!(pids.len() >= 2);
    let _ = (first, second);
}
