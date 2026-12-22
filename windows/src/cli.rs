//! `soul-port-cli`：与 macOS CLI 相同的子命令、退出码与 JSON 形状。
//!
//! stdout 只输出 JSON / 协议；日志与用法走 stderr。退出码：
//! 0 成功 / 2 参数错误 / 4 不在监听 / 5 守卫拒绝 / 6 同端口多 pid。

use crate::grouping;
use crate::guard::{KillDecision, KillDenyReason, KillSignal, KillTarget};
use crate::kill;
use crate::model::{ErrorDetail, FindReport, KillReport, ListReport, REPORT_VERSION};
use crate::report;
use crate::sampler;
use crate::VERSION;

fn stderr_line(message: &str) {
    eprintln!("[soul-port-cli] {message}");
}

fn usage() -> i32 {
    let text = "用法：
  soul-port-cli list [--json]
  soul-port-cli find <port> [--json]
  soul-port-cli kill (--pid <pid> | --port <port> | --pid <pid> --port <port>)
                   [--signal TERM|KILL] --yes [--json]
  soul-port-cli --version

退出码：0 成功 / 2 参数错误 / 4 不在监听 / 5 守卫拒绝 / 6 同端口多 pid
Windows：--signal 仅为兼容保留，实际一律 TerminateProcess 强制结束；
只列出当前用户 SID 的监听进程，不请求管理员权限。";
    eprintln!("{text}");
    2
}

fn print_json<T: serde::Serialize>(value: &T) -> bool {
    match report::to_json(value) {
        Ok(text) => {
            println!("{text}");
            true
        }
        Err(err) => {
            stderr_line(&err);
            false
        }
    }
}

fn emit_error(detail: ErrorDetail, json: bool, human: &str) {
    if json {
        let report = report::error_report(detail);
        let _ = print_json(&report);
    } else {
        stderr_line(human);
    }
}

fn human_list(report: &ListReport) {
    if report.ports.is_empty() {
        println!("没有可见的监听端口");
    } else {
        for group in &report.groups {
            println!("{}", group.label);
            for port in &group.ports {
                for record in report.ports.iter().filter(|record| {
                    record.port == *port
                        && record.group_key.clone().unwrap_or_else(|| {
                            grouping::key(record.cwd.as_deref(), record.executable.as_deref())
                        }) == group.key
                }) {
                    let pid = record
                        .pid
                        .map(|pid| pid.to_string())
                        .unwrap_or_else(|| "-".to_string());
                    let process = record.process.clone().unwrap_or_else(|| "?".to_string());
                    let command = record
                        .command_line
                        .clone()
                        .or_else(|| record.executable.clone())
                        .unwrap_or_default();
                    println!("  {port}\t{process}\t{pid}\t{command}");
                }
            }
        }
    }
    if !report.unavailable.is_empty() {
        let total: usize = report.unavailable.iter().map(|item| item.count).sum();
        println!("（另有 {total} 个监听进程不可见：权限或其他用户）");
    }
}

fn human_find(report: &FindReport) {
    for record in &report.matches {
        let pid = record
            .pid
            .map(|pid| pid.to_string())
            .unwrap_or_else(|| "-".to_string());
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            record.port,
            record.family,
            record.address,
            record.process.clone().unwrap_or_else(|| "?".to_string()),
            pid,
            record.cwd.clone().unwrap_or_else(|| "-".to_string())
        );
    }
}

fn command_list(json: bool) -> i32 {
    let sample = sampler::sample();
    if let Some(error) = sample.error {
        emit_error(
            ErrorDetail {
                code: "sample-failed".to_string(),
                reason: error.clone(),
                pid: None,
                port: None,
                pids: None,
            },
            json,
            &error,
        );
        if !json {
            return 1;
        }
        stderr_line(&error);
        return 1;
    }
    let report = report::list(&sample);
    if json {
        if !print_json(&report) {
            return 1;
        }
    } else {
        human_list(&report);
    }
    0
}

fn command_find(args: &[String], json: bool) -> i32 {
    let Some(port) = args.get(1).and_then(|value| value.parse::<u16>().ok()) else {
        stderr_line("find 需要一个端口号：soul-port-cli find 3000");
        return 2;
    };
    let sample = sampler::sample();
    if let Some(error) = sample.error {
        emit_error(
            ErrorDetail {
                code: "sample-failed".to_string(),
                reason: error.clone(),
                pid: None,
                port: None,
                pids: None,
            },
            json,
            &error,
        );
        if !json {
            return 1;
        }
        stderr_line(&error);
        return 1;
    }
    let report = report::find(port, &sample);
    if json {
        if !print_json(&report) {
            return 1;
        }
    } else {
        human_find(&report);
    }
    if report.matches.is_empty() {
        4
    } else {
        0
    }
}

fn command_kill(args: &[String], json: bool) -> i32 {
    let mut pid: Option<i32> = None;
    let mut port: Option<u16> = None;
    let mut signal_text = "TERM".to_string();
    let mut confirmed = false;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--pid" => {
                let Some(value) = args.get(index + 1) else {
                    stderr_line("--pid 需要一个整数");
                    return 2;
                };
                let Ok(value) = value.parse::<i32>() else {
                    stderr_line("--pid 需要一个整数");
                    return 2;
                };
                pid = Some(value);
                index += 2;
            }
            "--port" => {
                let Some(value) = args.get(index + 1) else {
                    stderr_line("--port 需要一个整数");
                    return 2;
                };
                let Ok(value) = value.parse::<u16>() else {
                    stderr_line("--port 需要一个整数");
                    return 2;
                };
                port = Some(value);
                index += 2;
            }
            "--signal" => {
                let Some(value) = args.get(index + 1) else {
                    stderr_line("--signal 需要 TERM 或 KILL");
                    return 2;
                };
                signal_text = value.clone();
                index += 2;
            }
            "--yes" => {
                confirmed = true;
                index += 1;
            }
            other => {
                stderr_line(&format!("未知参数 {other}"));
                return 2;
            }
        }
    }
    if pid.is_none() && port.is_none() {
        stderr_line("kill 需要 --pid 或 --port");
        return 2;
    }

    let signal = KillSignal::parse(&signal_text);
    let target = KillTarget::new(pid, port, signal, confirmed);
    let outcome = kill::execute_default(&target, std::process::id() as i32);

    if let Some(sampling_error) = outcome.sampling_error.clone() {
        let detail = ErrorDetail {
            code: "sample-failed".to_string(),
            reason: sampling_error.clone(),
            pid,
            port,
            pids: None,
        };
        if json {
            let report = report::error_report(detail);
            let _ = print_json(&report);
        }
        stderr_line(&sampling_error);
        return 1;
    }

    match outcome.decision {
        KillDecision::Deny(reason) => {
            let mut pids: Option<Vec<i32>> = None;
            if reason == KillDenyReason::Ambiguous {
                if let Some(port) = port {
                    // 歧义来自原始监听表（含其他用户/系统 pid），error.pids 也报全部 pid。
                    if let Ok(entries) = sampler::raw_listener_entries() {
                        pids = Some(sampler::pids_for_port(&entries, port));
                    }
                }
            }
            let detail = ErrorDetail {
                code: reason.error_code().to_string(),
                reason: reason.as_str().to_string(),
                pid,
                port,
                pids,
            };
            emit_error(detail, json, &format!("拒绝终止：{}", reason.as_str()));
            reason.exit_code()
        }
        KillDecision::Allow {
            pid: allowed_pid,
            port: allowed_port,
        } => {
            if !outcome.killed {
                let message = outcome
                    .message
                    .clone()
                    .unwrap_or_else(|| "终止进程失败".to_string());
                let detail = ErrorDetail {
                    code: "kill-failed".to_string(),
                    reason: message.clone(),
                    pid: Some(allowed_pid),
                    port: Some(allowed_port),
                    pids: None,
                };
                if json {
                    let report = report::error_report(detail);
                    let _ = print_json(&report);
                }
                stderr_line(&message);
                return 1;
            }
            let signal = target.signal.unwrap_or(KillSignal::Term);
            let report = KillReport {
                version: REPORT_VERSION,
                killed: true,
                pid: allowed_pid,
                port: allowed_port,
                signal: signal.as_str().to_string(),
                verified: outcome.verified,
                at: report::iso8601_now(),
            };
            if json {
                if !print_json(&report) {
                    return 1;
                }
            } else {
                println!(
                    "terminated pid {allowed_pid} (port {allowed_port}), signal={}, verified={}",
                    signal.as_str(),
                    outcome.verified
                );
            }
            0
        }
    }
}

pub fn run(mut args: Vec<String>) -> i32 {
    let json = args.iter().any(|arg| arg == "--json");
    args.retain(|arg| arg != "--json");
    let Some(command) = args.first() else {
        return usage();
    };
    match command.as_str() {
        "--version" => {
            println!("{VERSION}");
            0
        }
        "list" => command_list(json),
        "find" => command_find(&args, json),
        "kill" => command_kill(&args, json),
        _ => usage(),
    }
}
