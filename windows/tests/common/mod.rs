//! 集成测试共用：启动真实 Node 监听进程、临时目录、等待采样。
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct NodeListener {
    pub child: Child,
    pub port: u16,
    pub pid: i32,
}

impl NodeListener {
    pub fn spawn(host: &str, cwd: Option<&Path>) -> Self {
        Self::start(host, 0, cwd)
    }

    pub fn spawn_on(host: &str, port: u16) -> Self {
        Self::start(host, port, None)
    }

    fn start(host: &str, port: u16, cwd: Option<&Path>) -> Self {
        let code = format!(
            "const net=require(\"net\");const s=net.createServer(c=>c.end(\"ok\"));s.listen({port}, {host:?}, ()=>console.log(s.address().port));"
        );
        let mut command = Command::new("node");
        command
            .args(["-e", &code])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let mut child = command
            .spawn()
            .expect("启动 Node 监听失败：集成测试需要 PATH 里有 Node.js（CI 与开发机都有）");
        let stdout = child.stdout.take().expect("Node stdout 不可用");
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        reader.read_line(&mut line).expect("读取 Node 端口失败");
        let port: u16 = line
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("Node 没有输出端口：{line:?}"));
        let pid = child.id() as i32;
        Self { child, port, pid }
    }
}

impl Drop for NodeListener {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑定临时端口失败");
    listener.local_addr().expect("取临时端口失败").port()
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let suffix = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "soul-port-test-{tag}-{}-{nanos}-{suffix}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("创建临时目录失败");
    dir
}

pub fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut predicate: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    false
}

/// Windows 路径大小写不敏感；比较目录时统一折叠。
pub fn same_path(lhs: &str, rhs: &str) -> bool {
    let fold = |value: &str| value.replace('/', "\\").to_ascii_lowercase();
    fold(lhs).trim_end_matches('\\') == fold(rhs).trim_end_matches('\\')
}
