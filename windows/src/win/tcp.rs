//! `GetExtendedTcpTable(TCP_TABLE_OWNER_PID_LISTENER)` 枚举 TCP 监听（IPv4 + IPv6）。
//!
//! 只做 TCP，不做 UDP；不读取 `MIB_TCPROW` 之外的连接表，也不解析未知布局。

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::net::{Ipv4Addr, Ipv6Addr};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_LISTEN, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V4 => "ipv4",
            Self::V6 => "ipv6",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawListener {
    pub pid: u32,
    pub family: Family,
    pub address: String,
    pub port: u16,
}

/// 枚举当前系统全部 TCP 监听（含其他用户与系统进程）；可见性过滤在 sampler 里做。
pub fn listeners() -> Result<Vec<RawListener>, String> {
    let mut rows = Vec::new();
    rows.extend(query_v4()?);
    // 某些精简系统可能禁用 IPv6；这时 v6 表失败不算整体采样失败。
    if let Ok(v6) = query_v6() {
        rows.extend(v6);
    }
    Ok(rows)
}

fn table_bytes(size: u32) -> Vec<u64> {
    vec![0u64; (size as usize).div_ceil(8)]
}

fn query_v4() -> Result<Vec<RawListener>, String> {
    let mut size = 0u32;
    let mut attempt = 0;
    loop {
        let code = unsafe {
            GetExtendedTcpTable(
                None,
                &mut size,
                false,
                u32::from(AF_INET.0),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if code == ERROR_SUCCESS.0 && size == 0 {
            return Ok(Vec::new());
        }
        if code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(format!(
                "GetExtendedTcpTable(AF_INET) 失败，Win32 错误 {code}"
            ));
        }
        let mut buffer = table_bytes(size);
        let code = unsafe {
            GetExtendedTcpTable(
                Some(buffer.as_mut_ptr() as *mut c_void),
                &mut size,
                false,
                u32::from(AF_INET.0),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if code == ERROR_INSUFFICIENT_BUFFER.0 && attempt < 3 {
            attempt += 1;
            continue;
        }
        if code != ERROR_SUCCESS.0 {
            return Err(format!(
                "GetExtendedTcpTable(AF_INET) 失败，Win32 错误 {code}"
            ));
        }
        return Ok(parse_v4(&buffer, size as usize));
    }
}

fn query_v6() -> Result<Vec<RawListener>, String> {
    let mut size = 0u32;
    let mut attempt = 0;
    loop {
        let code = unsafe {
            GetExtendedTcpTable(
                None,
                &mut size,
                false,
                u32::from(AF_INET6.0),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if code == ERROR_SUCCESS.0 && size == 0 {
            return Ok(Vec::new());
        }
        if code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(format!(
                "GetExtendedTcpTable(AF_INET6) 失败，Win32 错误 {code}"
            ));
        }
        let mut buffer = table_bytes(size);
        let code = unsafe {
            GetExtendedTcpTable(
                Some(buffer.as_mut_ptr() as *mut c_void),
                &mut size,
                false,
                u32::from(AF_INET6.0),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if code == ERROR_INSUFFICIENT_BUFFER.0 && attempt < 3 {
            attempt += 1;
            continue;
        }
        if code != ERROR_SUCCESS.0 {
            return Err(format!(
                "GetExtendedTcpTable(AF_INET6) 失败，Win32 错误 {code}"
            ));
        }
        return Ok(parse_v6(&buffer, size as usize));
    }
}

fn entry_count(buffer: &[u64], valid_bytes: usize) -> Option<usize> {
    if valid_bytes < size_of::<u32>() || buffer.is_empty() {
        return None;
    }
    let count = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const u32) } as usize;
    Some(count)
}

fn parse_v4(buffer: &[u64], valid_bytes: usize) -> Vec<RawListener> {
    let Some(count) = entry_count(buffer, valid_bytes) else {
        return Vec::new();
    };
    let header = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    let row_size = size_of::<MIB_TCPROW_OWNER_PID>();
    let capacity_bytes = buffer.len() * size_of::<u64>();
    let mut rows = Vec::with_capacity(count);
    for index in 0..count {
        let offset = header + index * row_size;
        if offset + row_size > valid_bytes || offset + row_size > capacity_bytes {
            break;
        }
        let row = unsafe {
            std::ptr::read_unaligned(
                (buffer.as_ptr() as *const u8).add(offset) as *const MIB_TCPROW_OWNER_PID
            )
        };
        if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
            continue;
        }
        let port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
        let address = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
        rows.push(RawListener {
            pid: row.dwOwningPid,
            family: Family::V4,
            address,
            port,
        });
    }
    rows
}

fn parse_v6(buffer: &[u64], valid_bytes: usize) -> Vec<RawListener> {
    let Some(count) = entry_count(buffer, valid_bytes) else {
        return Vec::new();
    };
    let header = offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
    let row_size = size_of::<MIB_TCP6ROW_OWNER_PID>();
    let capacity_bytes = buffer.len() * size_of::<u64>();
    let mut rows = Vec::with_capacity(count);
    for index in 0..count {
        let offset = header + index * row_size;
        if offset + row_size > valid_bytes || offset + row_size > capacity_bytes {
            break;
        }
        let row = unsafe {
            std::ptr::read_unaligned(
                (buffer.as_ptr() as *const u8).add(offset) as *const MIB_TCP6ROW_OWNER_PID
            )
        };
        if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
            continue;
        }
        let port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
        let mut address = Ipv6Addr::from(row.ucLocalAddr).to_string();
        if row.dwLocalScopeId != 0 {
            address.push_str(&format!("%{}", row.dwLocalScopeId));
        }
        rows.push(RawListener {
            pid: row.dwOwningPid,
            family: Family::V6,
            address,
            port,
        });
    }
    rows
}
