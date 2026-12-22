//! 把采样结果组装成与 macOS 兼容的 JSON 报告。

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::grouping;
use crate::model::{
    ErrorDetail, ErrorReport, FindReport, HostInfo, ListReport, PortGroup, PortRecord, Unavailable,
    REPORT_VERSION,
};
use crate::sampler::SampleResult;
use crate::win;

/// 用户家目录；用于把分组标签缩成 `~/…`。
pub fn home() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default()
}

/// 当前主机身份：Windows 用 SID 的 32 位散列作为现有 `uid` 字段。
pub fn host() -> HostInfo {
    let (uid, sid) = match crate::sampler::SamplingIdentity::current() {
        Ok(identity) => (identity.uid, Some(identity.sid_text)),
        Err(_) => (0, None),
    };
    HostInfo {
        user: win::current_user_name(),
        uid,
        sid,
    }
}

pub fn list(sample: &SampleResult) -> ListReport {
    let mut unavailable = Vec::new();
    if sample.unreadable_pids > 0 {
        unavailable.push(Unavailable {
            scope: "pid".to_string(),
            count: sample.unreadable_pids,
            reason: "permission".to_string(),
        });
    }
    if sample.other_user_pids > 0 {
        unavailable.push(Unavailable {
            scope: "pid".to_string(),
            count: sample.other_user_pids,
            reason: "other-user".to_string(),
        });
    }
    ListReport {
        version: REPORT_VERSION,
        generated_at: iso8601_now(),
        sampled_ms: sample.elapsed_ms,
        host: host(),
        ports: sample.records.clone(),
        groups: grouping::groups(&sample.records, &home()),
        unavailable,
    }
}

pub fn find(port: u16, sample: &SampleResult) -> FindReport {
    FindReport {
        version: REPORT_VERSION,
        port,
        matches: sample
            .records
            .iter()
            .filter(|record| record.port == port)
            .cloned()
            .collect(),
    }
}

pub fn error_report(detail: ErrorDetail) -> ErrorReport {
    ErrorReport {
        version: REPORT_VERSION,
        error: detail,
    }
}

pub fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|err| format!("JSON 编码失败：{err}"))
}

/// 当前 UTC 时间，精确到秒：`2026-12-22T12:34:56Z`。
pub fn iso8601_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format_unix(seconds)
}

pub fn format_unix(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rem = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant 的 days-from-civil 逆算法（1970-01-01 为 0）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

/// 供测试与 CLI 使用：把读取监听集合后的记录按端口挑出来。
pub fn records_for_port(records: &[PortRecord], port: u16) -> Vec<PortRecord> {
    records
        .iter()
        .filter(|record| record.port == port)
        .cloned()
        .collect()
}

/// 分组辅助：测试与 CLI 人类输出共用。
pub fn groups(records: &[PortRecord], home: &str) -> Vec<PortGroup> {
    grouping::groups(records, home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::SampleResult;

    #[test]
    fn iso8601_formats_known_timestamps() {
        assert_eq!(format_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_unix(1_735_689_599), "2024-12-31T23:59:59Z");
        assert_eq!(format_unix(1_735_689_600), "2025-01-01T00:00:00Z");
        assert_eq!(format_unix(1_797_971_200), "2026-12-22T20:26:40Z");
        assert_eq!(format_unix(1_798_000_000), "2026-12-23T04:26:40Z");
    }

    #[test]
    fn list_report_has_version_fields_and_unavailable_breakdown() {
        let sample = SampleResult {
            records: vec![],
            unreadable_pids: 2,
            other_user_pids: 3,
            elapsed_ms: 12,
            error: None,
        };
        let report = list(&sample);
        assert_eq!(report.version, 1);
        assert_eq!(report.sampled_ms, 12);
        assert_eq!(report.unavailable.len(), 2);
        assert_eq!(report.unavailable[0].reason, "permission");
        assert_eq!(report.unavailable[0].count, 2);
        assert_eq!(report.unavailable[1].reason, "other-user");
        assert_eq!(report.unavailable[1].count, 3);
        let json = serde_json::to_value(&report).unwrap();
        for key in [
            "version",
            "generatedAt",
            "sampledMs",
            "host",
            "ports",
            "groups",
            "unavailable",
        ] {
            assert!(json.get(key).is_some(), "缺少字段 {key}");
        }
    }

    #[test]
    fn find_report_filters_port_and_keeps_empty_matches() {
        let record = PortRecord {
            port: 3000,
            protocol: "tcp".into(),
            family: "ipv4".into(),
            address: "127.0.0.1".into(),
            also_ipv6: false,
            pid: Some(1),
            process: None,
            executable: None,
            cwd: None,
            command_line: None,
            uid: 0,
            sid: None,
            can_kill: false,
            reason: None,
            group_key: None,
        };
        let sample = SampleResult {
            records: vec![record.clone()],
            unreadable_pids: 0,
            other_user_pids: 0,
            elapsed_ms: 1,
            error: None,
        };
        let hit = find(3000, &sample);
        assert_eq!(hit.matches.len(), 1);
        let miss = find(4000, &sample);
        assert!(miss.matches.is_empty());
        let value = serde_json::to_value(&miss).unwrap();
        assert_eq!(value["matches"], serde_json::json!([]));
        assert_eq!(value["version"], 1);
        assert_eq!(value["port"], 4000);
    }

    #[test]
    fn error_report_shape_matches_swift() {
        let report = error_report(ErrorDetail {
            code: "forbidden".into(),
            reason: "systemProcess".into(),
            pid: Some(4),
            port: None,
            pids: None,
        });
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["error"]["code"], "forbidden");
        assert_eq!(value["error"]["reason"], "systemProcess");
        assert!(value["error"]["port"].is_null());
        assert!(value["error"]["pids"].is_null());
    }
}
