//! JSON 报告的数据形状。
//!
//! 字段与 `Sources/SoulPortCore/PortRecord.swift` / `Report.swift` 对齐：
//! `version: 1`、camelCase（`protocol` 是唯一不按 camelCase 命名的字段）、
//! 可选字段显式输出 `null`。Windows 只在末尾增加 `sid` 字段，不改已有字段。

use serde::{Deserialize, Serialize};

pub const REPORT_VERSION: u32 = 1;

/// 一条监听记录。`list --json` 的 `ports[]` 元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortRecord {
    pub port: u16,
    /// 与 Swift `PortRecord.proto` 的编码键 `protocol` 对齐。
    pub protocol: String,
    pub family: String,
    pub address: String,
    #[serde(rename = "alsoIPv6")]
    pub also_ipv6: bool,
    pub pid: Option<i32>,
    pub process: Option<String>,
    pub executable: Option<String>,
    pub cwd: Option<String>,
    pub command_line: Option<String>,
    /// macOS 的 uid 字段；Windows 用当前用户 SID 的稳定 32 位散列（FNV-1a）。
    pub uid: u32,
    /// 只增字段：进程所有者的字符串 SID，例如 `S-1-5-21-...`。
    pub sid: Option<String>,
    pub can_kill: bool,
    pub reason: Option<String>,
    pub group_key: Option<String>,
}

impl PortRecord {
    /// 命令行超过 512 字符截断并加省略号；与 Swift 一致。
    pub fn truncate_command_line(value: &str) -> String {
        if value.chars().count() <= 512 {
            return value.to_string();
        }
        let head: String = value.chars().take(511).collect();
        format!("{head}…")
    }
}

/// 一个 cwd 分组。`groups[]` 只带端口号，明细仍在 `ports[]`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortGroup {
    pub key: String,
    pub label: String,
    pub ports: Vec<u16>,
}

/// 读不到或已隐藏的监听进程聚合数；不伪造行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unavailable {
    pub scope: String,
    pub count: usize,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    pub user: String,
    /// macOS 的 uid；Windows 是 SID 散列，与行里的 `uid` 一致。
    pub uid: u32,
    /// 只增字段：当前用户的字符串 SID。
    pub sid: Option<String>,
}

/// `list --json` / `refresh --json` 的完整报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListReport {
    pub version: u32,
    pub generated_at: String,
    pub sampled_ms: u64,
    pub host: HostInfo,
    pub ports: Vec<PortRecord>,
    pub groups: Vec<PortGroup>,
    pub unavailable: Vec<Unavailable>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FindReport {
    pub version: u32,
    pub port: u16,
    pub matches: Vec<PortRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KillReport {
    pub version: u32,
    pub killed: bool,
    pub pid: i32,
    pub port: u16,
    pub signal: String,
    pub verified: bool,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: String,
    pub reason: String,
    pub pid: Option<i32>,
    pub port: Option<u16>,
    pub pids: Option<Vec<i32>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReport {
    pub version: u32,
    pub error: ErrorDetail,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_serializes_swift_field_names_and_explicit_nulls() {
        let record = PortRecord {
            port: 3000,
            protocol: "tcp".into(),
            family: "ipv4".into(),
            address: "127.0.0.1".into(),
            also_ipv6: false,
            pid: Some(1234),
            process: Some("node.exe".into()),
            executable: None,
            cwd: None,
            command_line: None,
            uid: 42,
            sid: Some("S-1-5-21-1".into()),
            can_kill: true,
            reason: None,
            group_key: Some("C:\\work".into()),
        };
        let value = serde_json::to_value(&record).unwrap();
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
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        // 显式 null，不省略键。
        assert!(value.get("executable").unwrap().is_null());
        assert!(value.get("reason").unwrap().is_null());
        assert_eq!(value["protocol"], "tcp");
    }

    #[test]
    fn command_line_truncates_to_512_with_ellipsis() {
        let short = "a".repeat(512);
        assert_eq!(PortRecord::truncate_command_line(&short), short);
        let long = "a".repeat(513);
        let truncated = PortRecord::truncate_command_line(&long);
        assert_eq!(truncated.chars().count(), 512);
        assert!(truncated.ends_with('…'));
        let wide = "端口".repeat(300);
        assert_eq!(
            PortRecord::truncate_command_line(&wide).chars().count(),
            512
        );
    }
}
