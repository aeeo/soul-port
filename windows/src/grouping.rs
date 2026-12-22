//! cwd 分组规则：与 `Sources/SoulPortCore/Grouping.swift` 对齐，路径规则按 Windows。
//!
//! cwd 优先；cwd 为空或根目录（`C:\`、UNC 根、`/`）时退到可执行文件父目录；
//! 都没有则 `unknown`。家目录内缩成 `~`。组内端口升序；组间端口数降序、
//! 再按 key 升序；`unknown` 永远最后。

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{PortGroup, PortRecord};

pub const UNKNOWN_KEY: &str = "unknown";
pub const UNKNOWN_LABEL: &str = "未知来源";

fn is_ascii_drive_letter(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
}

/// 是不是一个「根」路径：`/`、`\`、`C:`、`C:\`、`C:/`、`\\server\share`。
pub fn is_root_dir(path: &str) -> bool {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[1] == b':' && is_ascii_drive_letter(bytes[0]) {
        return true;
    }
    if let Some(unc) = trimmed.strip_prefix("\\\\") {
        let components = unc
            .split(['\\', '/'])
            .filter(|component| !component.is_empty())
            .count();
        if components <= 2 {
            return true;
        }
    }
    false
}

/// 一个 Windows 绝对路径：`C:\...`、`C:/...` 或 UNC `\\server\share\...`。
fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && is_ascii_drive_letter(bytes[0])
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    path.starts_with("\\\\")
}

/// 可执行文件的父目录；路径没有目录成分或父目录本身是根时返回 None。
pub fn parent_dir(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let index = trimmed.rfind(['\\', '/'])?;
    let parent = &trimmed[..index];
    if parent.is_empty() || is_root_dir(parent) {
        return None;
    }
    Some(parent)
}

/// cwd 优先；cwd 是根目录或空时退到可执行文件父目录；都没有则 `unknown`。
pub fn key(cwd: Option<&str>, executable: Option<&str>) -> String {
    if let Some(cwd) = cwd {
        if !cwd.is_empty() && !is_root_dir(cwd) {
            return cwd.to_string();
        }
    }
    if let Some(executable) = executable {
        if !executable.is_empty() && is_absolute_path(executable) {
            if let Some(parent) = parent_dir(executable) {
                return parent.to_string();
            }
        }
    }
    UNKNOWN_KEY.to_string()
}

/// ASCII 小写 + 斜杠归一，字节长度保持不变，便于按字节切片。
fn fold(path: &str) -> String {
    path.chars()
        .map(|c| {
            if c == '/' {
                '\\'
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}

/// 家目录内缩成 `~/…`；家目录外保持原路径；unknown 用固定标签。
pub fn label(for_key: &str, home: &str) -> String {
    if for_key == UNKNOWN_KEY {
        return UNKNOWN_LABEL.to_string();
    }
    let folded_home = fold(home.trim_end_matches(['\\', '/']));
    if folded_home.is_empty() {
        return for_key.to_string();
    }
    let folded_key = fold(for_key);
    if folded_key == folded_home {
        return "~".to_string();
    }
    let prefix = format!("{folded_home}\\");
    if folded_key.starts_with(&prefix) {
        // fold 不改变字节长度，可以安全地从原 key 切片保留原大小写。
        let suffix = &for_key[folded_home.len()..];
        return format!("~{suffix}");
    }
    for_key.to_string()
}

/// 组内端口升序；组间按端口数降序、再按 key 升序；unknown 永远最后。
pub fn groups(records: &[PortRecord], home: &str) -> Vec<PortGroup> {
    let mut buckets: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for record in records {
        let group_key = record
            .group_key
            .clone()
            .unwrap_or_else(|| key(record.cwd.as_deref(), record.executable.as_deref()));
        buckets.entry(group_key).or_default().insert(record.port);
    }
    let mut groups: Vec<PortGroup> = buckets
        .into_iter()
        .map(|(group_key, ports)| {
            let label = label(&group_key, home);
            PortGroup {
                key: group_key,
                label,
                ports: ports.into_iter().collect(),
            }
        })
        .collect();
    groups.sort_by(|lhs, rhs| {
        let lhs_unknown = lhs.key == UNKNOWN_KEY;
        let rhs_unknown = rhs.key == UNKNOWN_KEY;
        if lhs_unknown != rhs_unknown {
            return if lhs_unknown {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            };
        }
        if lhs.ports.len() != rhs.ports.len() {
            return rhs.ports.len().cmp(&lhs.ports.len());
        }
        lhs.key.cmp(&rhs.key)
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(port: u16, group_key: &str) -> PortRecord {
        PortRecord {
            port,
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
            group_key: Some(group_key.to_string()),
        }
    }

    #[test]
    fn root_detection() {
        assert!(is_root_dir("C:\\"));
        assert!(is_root_dir("C:/"));
        assert!(is_root_dir("C:"));
        assert!(is_root_dir("/"));
        assert!(is_root_dir("\\\\server\\share"));
        assert!(is_root_dir(""));
        assert!(!is_root_dir("C:\\work"));
        assert!(!is_root_dir("\\\\server\\share\\dir"));
    }

    #[test]
    fn cwd_then_parent_then_unknown() {
        assert_eq!(
            key(Some("C:\\work\\app"), Some("C:\\x\\a.exe")),
            "C:\\work\\app"
        );
        assert_eq!(
            key(Some("C:\\"), Some("C:\\Program Files\\x\\a.exe")),
            "C:\\Program Files\\x"
        );
        assert_eq!(
            key(Some(""), Some("C:\\Program Files\\x\\a.exe")),
            "C:\\Program Files\\x"
        );
        assert_eq!(key(None, Some("C:\\a.exe")), "unknown");
        assert_eq!(key(None, Some("relative\\a.exe")), "unknown");
        assert_eq!(key(None, None), "unknown");
        assert_eq!(key(Some("C:\\"), Some("relative.exe")), "unknown");
    }

    #[test]
    fn home_label_is_case_insensitive_and_keeps_suffix() {
        let home = "C:\\Users\\z";
        assert_eq!(label(home, home), "~");
        assert_eq!(label("C:\\Users\\z\\Project", home), "~\\Project");
        assert_eq!(label("c:\\users\\z\\Project", home), "~\\Project");
        // 保留原 key 的分隔符；PEB 给出的 Windows 路径是反斜杠。
        assert_eq!(label("C:/Users/z/Project", home), "~/Project");
        assert_eq!(label("C:\\Users\\other\\x", home), "C:\\Users\\other\\x");
        assert_eq!(label("C:\\Users\\zebra", home), "C:\\Users\\zebra");
        assert_eq!(label(UNKNOWN_KEY, home), UNKNOWN_LABEL);
    }

    #[test]
    fn groups_sort_unknown_last_then_count_then_key() {
        let records = vec![
            record(3000, "C:\\b"),
            record(3001, "C:\\b"),
            record(4000, "C:\\a"),
            record(5000, UNKNOWN_KEY),
        ];
        let groups = groups(&records, "C:\\Users\\z");
        let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, vec!["C:\\b", "C:\\a", UNKNOWN_KEY]);
        assert_eq!(groups[0].ports, vec![3000, 3001]);
        assert_eq!(groups[1].ports, vec![4000]);
        assert_eq!(groups[2].label, UNKNOWN_LABEL);
    }

    #[test]
    fn port_sets_deduplicate_same_port_in_group() {
        let records = vec![record(3000, "C:\\a"), record(3000, "C:\\a")];
        let groups = groups(&records, "C:\\Users\\z");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].ports, vec![3000]);
    }
}
