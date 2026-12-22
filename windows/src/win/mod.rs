//! Windows FFI 薄层：SID / 进程信息 / 结束进程。
//!
//! 这里只做系统调用与数据搬运，不包含产品规则（规则在 sampler / guard / kill）。

pub mod tcp;

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows::core::PWSTR;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    EqualSid, GetLengthSid, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, PROCESS_VM_READ,
};

use crate::model::PortRecord;

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const PROCESS_COMMAND_LINE_INFORMATION: PROCESSINFOCLASS = PROCESSINFOCLASS(60);
const PROCESS_BASIC_INFORMATION_CLASS: PROCESSINFOCLASS = PROCESSINFOCLASS(0);

/// PEB 与 RTL_USER_PROCESS_PARAMETERS 在 x64 Windows 10/11 上稳定的偏移。
/// 只支持 x64（产品范围），不猜 32 位布局。
#[cfg(target_arch = "x86_64")]
const PEB_PROCESS_PARAMETERS_OFFSET: usize = 0x20;
#[cfg(target_arch = "x86_64")]
const PROCESS_PARAMETERS_CURRENT_DIRECTORY_OFFSET: usize = 0x38;

/// 自己持有、Drop 时 CloseHandle 的句柄。
pub struct OwnedHandle(pub HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// 进程 token 里的用户 SID：去重比较用 `EqualSid`，JSON 里用字符串与 32 位散列。
#[derive(Clone)]
pub struct Sid {
    /// 用 u64 保证 8 字节对齐，便于把原始指针交给 `EqualSid` / `GetLengthSid`。
    words: Vec<u64>,
    len: usize,
}

impl std::fmt::Debug for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sid({})", self.to_string_lossy())
    }
}

impl Sid {
    fn from_bytes(bytes: &[u8]) -> Self {
        let words_len = bytes.len().div_ceil(8);
        let mut words = vec![0u64; words_len];
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), words.as_mut_ptr() as *mut u8, bytes.len());
        }
        Self {
            words,
            len: bytes.len(),
        }
    }

    pub fn as_ptr(&self) -> PSID {
        PSID(self.words.as_ptr() as *mut c_void)
    }

    pub fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.words.as_ptr() as *const u8, self.len) }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// SID 的稳定 32 位散列（FNV-1a），作为现有 JSON 的 `uid` 数字字段。
    pub fn hash32(&self) -> u32 {
        let mut hash: u32 = 0x811c_9dc5;
        for byte in self.bytes() {
            hash ^= u32::from(*byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        hash
    }

    /// SID 的规范字符串，例如 `S-1-5-21-...`。
    pub fn to_string_lossy(&self) -> String {
        sid_to_string(self.bytes())
    }

    pub fn equals(&self, other: &Sid) -> bool {
        if self.len != other.len {
            return false;
        }
        // 产品要求按 SID 判定可见范围；直接调用 EqualSid，不比较用户名。
        unsafe { EqualSid(self.as_ptr(), other.as_ptr()).is_ok() }
    }
}

/// 把二进制 SID 转成 `S-1-5-21-...` 形式；布局：Revision、SubAuthorityCount、
/// 6 字节大端 IdentifierAuthority、若干 4 字节小端 SubAuthority。
pub fn sid_to_string(bytes: &[u8]) -> String {
    if bytes.len() < 8 {
        return String::new();
    }
    let revision = bytes[0];
    let count = bytes[1] as usize;
    if bytes.len() < 8 + count * 4 {
        return String::new();
    }
    let authority = bytes[2..8]
        .iter()
        .fold(0u64, |value, byte| (value << 8) | u64::from(*byte));
    let mut text = format!("S-{revision}-{authority}");
    for index in 0..count {
        let start = 8 + index * 4;
        let sub = u32::from_le_bytes([
            bytes[start],
            bytes[start + 1],
            bytes[start + 2],
            bytes[start + 3],
        ]);
        text.push('-');
        text.push_str(&sub.to_string());
    }
    text
}

fn sid_from_token(token: HANDLE) -> Result<Sid, String> {
    let mut needed = 0u32;
    // 第一次调用只取长度，预期 ERROR_INSUFFICIENT_BUFFER。
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        return Err("GetTokenInformation(TokenUser) 返回长度 0".to_string());
    }
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        )
    }
    .map_err(|err| format!("GetTokenInformation(TokenUser) 失败：{err}"))?;

    let token_user: TOKEN_USER =
        unsafe { ptr::read_unaligned(buffer.as_ptr() as *const TOKEN_USER) };
    let raw_sid = token_user.User.Sid;
    let length = unsafe { GetLengthSid(raw_sid) };
    if length == 0 || length as usize > needed as usize {
        return Err("SID 长度无效".to_string());
    }
    let bytes = unsafe { std::slice::from_raw_parts(raw_sid.0 as *const u8, length as usize) };
    Ok(Sid::from_bytes(bytes))
}

/// 当前用户的 SID。
pub fn current_user_sid() -> Result<Sid, String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|err| format!("OpenProcessToken(当前进程) 失败：{err}"))?;
    let token = OwnedHandle(token);
    sid_from_token(token.0)
}

/// 指定 pid 的进程 token 用户 SID；进程已退出或不可读时返回 Err。
pub fn process_sid(pid: u32) -> Result<Sid, String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(|err| format!("OpenProcess({pid}) 失败：{err}"))?;
    let process = OwnedHandle(process);
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }
        .map_err(|err| format!("OpenProcessToken({pid}) 失败：{err}"))?;
    let token = OwnedHandle(token);
    sid_from_token(token.0)
}

/// 只读探测 pid 的 SID 散列；不要求它在监听集合里。用于拒绝他人/系统进程。
pub fn process_uid(pid: i32) -> Option<u32> {
    if pid <= 0 {
        return None;
    }
    process_sid(pid as u32).ok().map(|sid| sid.hash32())
}

pub fn current_user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
}

/// 进程元数据：可执行路径、进程名、cwd 与命令行。单项读不到就是 None。
#[derive(Debug, Clone, Default)]
pub struct ProcessMeta {
    pub name: Option<String>,
    pub executable: Option<String>,
    pub cwd: Option<String>,
    pub command_line: Option<String>,
}

fn query_image_path(process: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    if size == 0 || size as usize > buffer.len() {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer[..size as usize]);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// `NtQueryInformationProcess(ProcessCommandLineInformation)` 返回的 UNICODE_STRING
/// 指向传入缓冲区内部。
fn query_command_line(process: HANDLE) -> Option<String> {
    let mut capacity = 4096usize;
    for _ in 0..4 {
        let mut words = vec![0u64; capacity.div_ceil(8)];
        let mut returned = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                PROCESS_COMMAND_LINE_INFORMATION,
                words.as_mut_ptr() as *mut c_void,
                (words.len() * size_of::<u64>()) as u32,
                &mut returned,
            )
        };
        if status.0 >= 0 {
            let length = unsafe { ptr::read_unaligned(words.as_ptr() as *const u16) } as usize;
            let buffer_ptr = unsafe {
                ptr::read_unaligned((words.as_ptr() as *const u8).add(8) as *const usize)
            };
            let base = words.as_ptr() as usize;
            let total = words.len() * size_of::<u64>();
            if buffer_ptr < base || length == 0 {
                return None;
            }
            let offset = buffer_ptr - base;
            if offset > total || length > total - offset || length % 2 != 0 {
                return None;
            }
            let data =
                unsafe { std::slice::from_raw_parts((base + offset) as *const u16, length / 2) };
            let text = String::from_utf16_lossy(data)
                .trim_end_matches('\0')
                .to_string();
            return if text.is_empty() { None } else { Some(text) };
        }
        if status.0 == STATUS_INFO_LENGTH_MISMATCH || status.0 == STATUS_BUFFER_TOO_SMALL {
            let needed = returned as usize;
            if needed == 0 || needed > 1 << 20 {
                return None;
            }
            capacity = needed + size_of::<u64>();
            continue;
        }
        return None;
    }
    None
}

fn read_process_memory(process: HANDLE, address: usize, out: &mut [u8]) -> bool {
    if address == 0 || out.is_empty() {
        return false;
    }
    unsafe {
        ReadProcessMemory(
            process,
            address as *const c_void,
            out.as_mut_ptr() as *mut c_void,
            out.len(),
            None,
        )
    }
    .is_ok()
}

/// 从 PEB 读取当前目录（x64 布局）。读不到就返回 None，由 Grouping 兜底。
#[cfg(target_arch = "x86_64")]
fn query_cwd(process: HANDLE) -> Option<String> {
    #[repr(C)]
    struct ProcessBasicInformation {
        exit_status: i32,
        _padding: i32,
        peb_base_address: *mut c_void,
        affinity_mask: usize,
        base_priority: i32,
        _padding2: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
    }

    let mut info = ProcessBasicInformation {
        exit_status: 0,
        _padding: 0,
        peb_base_address: ptr::null_mut(),
        affinity_mask: 0,
        base_priority: 0,
        _padding2: 0,
        unique_process_id: 0,
        inherited_from_unique_process_id: 0,
    };
    let mut returned = 0u32;
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            PROCESS_BASIC_INFORMATION_CLASS,
            &mut info as *mut ProcessBasicInformation as *mut c_void,
            size_of::<ProcessBasicInformation>() as u32,
            &mut returned,
        )
    };
    if status.0 < 0 || info.peb_base_address.is_null() {
        return None;
    }

    let peb_address = info.peb_base_address as usize;
    let mut parameters = 0usize;
    if !read_process_memory(
        process,
        peb_address + PEB_PROCESS_PARAMETERS_OFFSET,
        unsafe {
            std::slice::from_raw_parts_mut(
                &mut parameters as *mut usize as *mut u8,
                size_of::<usize>(),
            )
        },
    ) || parameters == 0
    {
        return None;
    }

    // RTL_USER_PROCESS_PARAMETERS.CurrentDirectory.DosPath 是 UNICODE_STRING。
    let mut header = [0u8; 16];
    if !read_process_memory(
        process,
        parameters + PROCESS_PARAMETERS_CURRENT_DIRECTORY_OFFSET,
        &mut header,
    ) {
        return None;
    }
    let length = u16::from_le_bytes([header[0], header[1]]) as usize;
    let buffer_ptr = usize::from_le_bytes(header[8..16].try_into().ok()?);
    if length == 0 || length > 65534 || buffer_ptr == 0 {
        return None;
    }
    let mut data = vec![0u16; length / 2];
    if !read_process_memory(process, buffer_ptr, unsafe {
        std::slice::from_raw_parts_mut(data.as_mut_ptr() as *mut u8, length)
    }) {
        return None;
    }
    let text = String::from_utf16_lossy(&data)
        .trim_end_matches('\0')
        .to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn query_cwd(_process: HANDLE) -> Option<String> {
    None
}

/// 读取进程元数据。用有限信息句柄取路径/命令行，另开带 VM_READ 的句柄读 cwd。
pub fn process_meta(pid: u32) -> ProcessMeta {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return ProcessMeta::default();
    };
    let process = OwnedHandle(process);
    let executable = query_image_path(process.0);
    let name = executable
        .as_ref()
        .and_then(|path| path.rsplit(['\\', '/']).next())
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let command_line =
        query_command_line(process.0).map(|line| PortRecord::truncate_command_line(&line));

    let cwd = match unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
    {
        Ok(handle) => {
            let handle = OwnedHandle(handle);
            query_cwd(handle.0)
        }
        Err(_) => None,
    };

    ProcessMeta {
        name,
        executable,
        cwd,
        command_line,
    }
}

/// 结束进程：Windows 没有 TERM/KILL，统一 `TerminateProcess`（强制结束）。
pub fn terminate_pid(pid: i32) -> Result<(), String> {
    if pid <= 0 {
        return Err(format!("无效 pid：{pid}"));
    }
    let process = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid as u32,
        )
    }
    .map_err(|err| format!("OpenProcess({pid}) 失败：{err}"))?;
    let process = OwnedHandle(process);
    unsafe { TerminateProcess(process.0, 1) }
        .map_err(|err| format!("TerminateProcess({pid}) 失败：{err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_string_matches_known_layout() {
        // S-1-5-21-1-2-3-1001
        let bytes = [
            1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0xE9, 0x03, 0,
            0,
        ];
        assert_eq!(sid_to_string(&bytes), "S-1-5-21-1-2-3-1001");
    }

    #[test]
    fn sid_hash_is_stable_and_distinct() {
        let a = Sid::from_bytes(&[1, 5, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]);
        let b = Sid::from_bytes(&[1, 5, 0, 0, 0, 0, 0, 5, 19, 0, 0, 0]);
        assert_eq!(a.hash32(), a.hash32());
        assert_ne!(a.hash32(), b.hash32());
        assert_eq!(a.bytes().len(), 12);
    }
}
