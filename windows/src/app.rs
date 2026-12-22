//! Windows GUI：Tauri 2 托盘 + 点击弹出的无边框面板。
//!
//! - 采样只发生在 App 启动、面板加载/打开、右键菜单「刷新」、结束进程前后；
//!   没有定时器，没有后台服务，没有轮询。
//! - 面板无边框、无任务栏、置顶、点外部关闭；左键托盘切换面板，右键菜单「打开面板 / 刷新 / 退出」。
//! - `--show-panel`：启动后采样并显示面板并保持运行，便于验收截图；
//!   `--selftest`：显示面板、等待 Web UI 调用一次采样、输出 JSON 后退出。
//!   `--log-file <path>` 或环境变量 `SOUL_PORT_GUI_LOG` 可把日志另写到文件
//!   （release 版是无控制台的 GUI 子系统，直接双击运行时 stdout 不可见）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Rect, Size, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::guard::{KillDecision, KillSignal, KillTarget};
use crate::kill;
use crate::model::ListReport;
use crate::report;
use crate::sampler;
use crate::VERSION;

const PANEL_LABEL: &str = "panel";
const TRAY_ID: &str = "main";
const PANEL_WIDTH: f64 = 460.0;
const PANEL_HEIGHT: f64 = 540.0;

static LOG_FILE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// 启动失败时给用户一个可读的 Win32 消息框（release 是无控制台 GUI 子系统）。
#[cfg(windows)]
fn show_startup_error(message: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND,
    };
    let title: Vec<u16> = "SoulPort 启动失败"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

struct PanelState {
    auto_hidden_at: Mutex<Option<Instant>>,
    /// 面板从显示到失焦之间是否真的获得过焦点；没有获得焦点时收到 Focused(false)
    /// 不能隐藏窗口（否则从终端启动的 `--show-panel` 会立刻消失）。
    panel_focused: AtomicBool,
    sample_calls: AtomicUsize,
    last_listeners: AtomicUsize,
    last_groups: AtomicUsize,
}

impl PanelState {
    fn new() -> Self {
        Self {
            auto_hidden_at: Mutex::new(None),
            panel_focused: AtomicBool::new(false),
            sample_calls: AtomicUsize::new(0),
            last_listeners: AtomicUsize::new(0),
            last_groups: AtomicUsize::new(0),
        }
    }
}

#[derive(Serialize)]
struct Info {
    version: &'static str,
    identifier: &'static str,
    shape: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KillUiResult {
    allowed: bool,
    killed: bool,
    verified: bool,
    reason: Option<String>,
    message: Option<String>,
    pid: Option<i32>,
    port: Option<u16>,
}

fn set_tooltip(handle: &AppHandle, text: &str) {
    if let Some(tray) = handle.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(text));
    }
}

/// 采样一次并更新托盘 tooltip；返回 (可见监听数, 分组数, 采样错误)。
fn refresh_tray(handle: &AppHandle) -> (usize, usize, Option<String>) {
    let sample = sampler::sample();
    if let Some(error) = sample.error.clone() {
        set_tooltip(handle, &format!("SoulPort：采样失败（{error}）"));
        return (0, 0, Some(error));
    }
    let report = report::list(&sample);
    let listeners = report.ports.len();
    let groups = report.groups.len();
    if let Some(state) = handle.try_state::<PanelState>() {
        state.last_listeners.store(listeners, Ordering::SeqCst);
        state.last_groups.store(groups, Ordering::SeqCst);
    }
    set_tooltip(handle, &format!("SoulPort：{listeners} 个可见监听端口"));
    (listeners, groups, None)
}

fn rect_physical(rect: &Rect, scale: f64) -> Option<(f64, f64, f64, f64)> {
    let (x, y) = match rect.position {
        Position::Physical(position) => (position.x as f64, position.y as f64),
        Position::Logical(position) => (position.x * scale, position.y * scale),
    };
    let (width, height) = match rect.size {
        Size::Physical(size) => (size.width as f64, size.height as f64),
        Size::Logical(size) => (size.width * scale, size.height * scale),
    };
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some((x, y, width, height))
}

/// 贴近托盘：托盘在屏幕下半部就放在上方，否则放在下方；夹紧到显示器工作区。
fn position_panel(handle: &AppHandle, window: &WebviewWindow, rect: Option<Rect>) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window
        .inner_size()
        .ok()
        .filter(|size| size.width > 0 && size.height > 0)
        .unwrap_or_else(|| {
            PhysicalSize::new(
                (PANEL_WIDTH * scale).round() as u32,
                (PANEL_HEIGHT * scale).round() as u32,
            )
        });
    let width = size.width as i32;
    let height = size.height as i32;
    let rect_physical = rect.as_ref().and_then(|rect| rect_physical(rect, scale));
    let monitor = rect_physical
        .and_then(|(x, y, _, _)| handle.monitor_from_point(x, y).ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let work = monitor.work_area();
    let left = work.position.x;
    let top = work.position.y;
    let right = left + work.size.width as i32;
    let bottom = top + work.size.height as i32;

    let (mut x, mut y) = match rect_physical {
        Some((rx, ry, rw, rh)) => {
            let center_x = rx + rw / 2.0;
            let center_y = ry + rh / 2.0;
            let x = (center_x - f64::from(width) / 2.0).round() as i32;
            let y = if center_y > f64::from(top + bottom) / 2.0 {
                ry.round() as i32 - height - 8
            } else {
                (ry + rh).round() as i32 + 8
            };
            (x, y)
        }
        // 没有托盘矩形（例如托盘不在当前显示器）：工作区右下角。
        None => (right - width - 12, bottom - height - 12),
    };
    let max_x = (right - width).max(left);
    let max_y = (bottom - height).max(top);
    x = x.clamp(left, max_x);
    y = y.clamp(top, max_y);
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

/// 显示面板；`rect` 为托盘图标矩形，None 时放在工作区右下角。
fn show_panel_window(handle: &AppHandle, rect: Option<Rect>, reposition: bool) -> bool {
    let Some(window) = handle.get_webview_window(PANEL_LABEL) else {
        return false;
    };
    if reposition || rect.is_some() {
        position_panel(handle, &window, rect);
    }
    if !window.is_visible().unwrap_or(false) {
        if let Some(state) = handle.try_state::<PanelState>() {
            state.panel_focused.store(false, Ordering::SeqCst);
        }
    }
    let _ = window.show();
    let _ = window.set_focus();
    window.is_visible().unwrap_or(false)
}

fn tray_rect(handle: &AppHandle) -> Option<Rect> {
    handle
        .tray_by_id(TRAY_ID)
        .and_then(|tray| tray.rect().ok().flatten())
}

/// 左键托盘：可见则隐藏；若面板刚因失焦自动隐藏，这次点击视为「关闭」，不再立刻重开。
fn on_tray_left_click(handle: &AppHandle, rect: Rect) {
    let Some(window) = handle.get_webview_window(PANEL_LABEL) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        if let Some(state) = handle.try_state::<PanelState>() {
            state.panel_focused.store(false, Ordering::SeqCst);
        }
        return;
    }
    let recently_auto_hidden = handle
        .try_state::<PanelState>()
        .and_then(|state| *state.auto_hidden_at.lock().unwrap())
        .is_some_and(|at| at.elapsed() < Duration::from_millis(400));
    if recently_auto_hidden {
        if let Some(state) = handle.try_state::<PanelState>() {
            *state.auto_hidden_at.lock().unwrap() = None;
        }
        return;
    }
    show_panel_window(handle, Some(rect), true);
}

fn focus_hidden(handle: &AppHandle, window: &WebviewWindow) {
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        if let Some(state) = handle.try_state::<PanelState>() {
            *state.auto_hidden_at.lock().unwrap() = Some(Instant::now());
            state.panel_focused.store(false, Ordering::SeqCst);
        }
    }
}

/// 日志：release 是无控制台 GUI 子系统，默认 stdout 可能不可见；同时尝试父控制台与日志文件。
fn emit_log(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{line}");
    let _ = writeln!(std::io::stderr(), "{line}");
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        if std::fs::OpenOptions::new()
            .write(true)
            .open("CONOUT$")
            .is_err()
        {
            unsafe {
                let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
        if let Ok(mut console) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            let _ = writeln!(console, "{line}");
        }
    }
    if let Some(Some(path)) = LOG_FILE.get() {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let operation = windows::core::w!("open");
        let result = unsafe {
            ShellExecuteW(
                None,
                operation,
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(format!(
                "打开浏览器失败（ShellExecuteW 返回 {:?}）",
                result.0
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err("仅 Windows 支持".to_string())
    }
}

#[tauri::command]
async fn ui_sample(app: AppHandle) -> Result<ListReport, String> {
    let result = tauri::async_runtime::spawn_blocking(|| {
        let sample = sampler::sample();
        match sample.error.clone() {
            Some(error) => Err(error),
            None => Ok(report::list(&sample)),
        }
    })
    .await
    .map_err(|err| format!("采样任务失败：{err}"))?;

    let state = app.state::<PanelState>();
    state.sample_calls.fetch_add(1, Ordering::SeqCst);
    match result {
        Ok(report) => {
            state
                .last_listeners
                .store(report.ports.len(), Ordering::SeqCst);
            state
                .last_groups
                .store(report.groups.len(), Ordering::SeqCst);
            set_tooltip(
                &app,
                &format!("SoulPort：{} 个可见监听端口", report.ports.len()),
            );
            Ok(report)
        }
        Err(error) => {
            set_tooltip(&app, "SoulPort：采样失败");
            Err(error)
        }
    }
}

#[tauri::command]
fn ui_info() -> Info {
    Info {
        version: VERSION,
        identifier: crate::APP_ID,
        shape: crate::SHAPE,
    }
}

#[tauri::command]
fn ui_open(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("port 必须在 1–65535".to_string());
    }
    open_in_browser(&format!("http://localhost:{port}"))
}

#[tauri::command]
async fn ui_kill(pid: i32, port: u16) -> Result<KillUiResult, String> {
    if port == 0 {
        return Err("port 必须在 1–65535".to_string());
    }
    let target = KillTarget::new(Some(pid), Some(port), Some(KillSignal::Kill), true);
    let self_pid = std::process::id() as i32;
    let outcome =
        tauri::async_runtime::spawn_blocking(move || kill::execute_default(&target, self_pid))
            .await
            .map_err(|err| format!("结束进程任务失败：{err}"))?;

    Ok(match outcome.decision {
        KillDecision::Allow { pid, port } => KillUiResult {
            allowed: true,
            killed: outcome.killed,
            verified: outcome.verified,
            reason: None,
            message: outcome.message.clone(),
            pid: Some(pid),
            port: Some(port),
        },
        KillDecision::Deny(reason) => KillUiResult {
            allowed: false,
            killed: false,
            verified: false,
            reason: Some(reason.as_str().to_string()),
            message: outcome.message.clone(),
            pid: Some(pid),
            port: Some(port),
        },
    })
}

#[tauri::command]
fn ui_hide(window: WebviewWindow) {
    let _ = window.hide();
}

/// 启动 GUI。`args` 只认 `--show-panel`、`--selftest`、`--log-file <path>`。
pub fn run(args: Vec<String>) {
    let selftest = args.iter().any(|arg| arg == "--selftest");
    let show_panel = args.iter().any(|arg| arg == "--show-panel");
    let log_arg = args
        .iter()
        .position(|arg| arg == "--log-file")
        .and_then(|index| args.get(index + 1))
        .map(PathBuf::from);
    let log_file = log_arg.or_else(|| {
        std::env::var_os("SOUL_PORT_GUI_LOG")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    });
    let _ = LOG_FILE.set(log_file);

    let builder = tauri::Builder::default().invoke_handler(tauri::generate_handler![
        ui_sample, ui_info, ui_open, ui_kill, ui_hide
    ]);

    let app = match builder
        .setup(move |app| {
            let handle = app.handle().clone();

            // App 启动采样一次：托盘 tooltip 的初始计数。
            let initial = sampler::sample();
            let (initial_listeners, initial_groups, initial_tooltip) = match &initial.error {
                Some(error) => (
                    0,
                    0,
                    format!("SoulPort：采样失败（{error}）"),
                ),
                None => {
                    let report = report::list(&initial);
                    (
                        report.ports.len(),
                        report.groups.len(),
                        format!("SoulPort：{} 个可见监听端口", report.ports.len()),
                    )
                }
            };

            let state = PanelState::new();
            state
                .last_listeners
                .store(initial_listeners, Ordering::SeqCst);
            state.last_groups.store(initial_groups, Ordering::SeqCst);
            app.manage(state);

            // 无边框、无任务栏、置顶、默认隐藏的面板窗口。
            let window = WebviewWindowBuilder::new(
                &handle,
                PANEL_LABEL,
                WebviewUrl::App("index.html".into()),
            )
            .title("SoulPort")
            .inner_size(PANEL_WIDTH, PANEL_HEIGHT)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .decorations(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .shadow(true)
            .visible(false)
            .build()?;

            let hide_window = window.clone();
            let focus_handle = handle.clone();
            window.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = hide_window.hide();
                }
                WindowEvent::Focused(true) => {
                    if let Some(state) = focus_handle.try_state::<PanelState>() {
                        state.panel_focused.store(true, Ordering::SeqCst);
                    }
                }
                WindowEvent::Focused(false) => {
                    let was_focused = focus_handle
                        .try_state::<PanelState>()
                        .map(|state| state.panel_focused.swap(false, Ordering::SeqCst))
                        .unwrap_or(true);
                    if was_focused {
                        focus_hidden(&focus_handle, &hide_window);
                    }
                }
                _ => {}
            });

            let open_item = MenuItem::with_id(&handle, "open", "打开面板", true, None::<&str>)?;
            let refresh_item = MenuItem::with_id(&handle, "refresh", "刷新", true, None::<&str>)?;
            let separator = PredefinedMenuItem::separator(&handle)?;
            let quit_item = MenuItem::with_id(&handle, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(&handle, &[&open_item, &refresh_item, &separator, &quit_item])?;

            TrayIconBuilder::with_id(TRAY_ID)
                .icon(tauri::include_image!("../Resources/AppIcon-32.png"))
                .tooltip(initial_tooltip)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => {
                        let rect = tray_rect(app);
                        show_panel_window(app, rect, true);
                    }
                    "refresh" => {
                        let (listeners, groups, error) = refresh_tray(app);
                        match error {
                            Some(error) => eprintln!("[soul-port] 刷新采样失败：{error}"),
                            None => eprintln!("[soul-port] 刷新：{listeners} 个监听，{groups} 个分组"),
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        rect,
                        ..
                    } = event
                    {
                        on_tray_left_click(tray.app_handle(), rect);
                    }
                })
                .build(&handle)?;

            // 验收开关：启动后显示面板并打印一行日志；--show-panel 保持进程存活。
            if show_panel || selftest {
                let log_handle = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(350));
                    let h = log_handle.clone();
                    let _ = log_handle.run_on_main_thread(move || {
                        let (listeners, groups, error) = refresh_tray(&h);
                        let rect = tray_rect(&h);
                        let visible = show_panel_window(&h, rect, true);
                        match error {
                            Some(error) => emit_log(&format!(
                                "[soul-port] show-panel: version={VERSION} pid={} panel={visible} sampleError={error}",
                                std::process::id()
                            )),
                            None => emit_log(&format!(
                                "[soul-port] show-panel: version={VERSION} pid={} panel={visible} listeners={listeners} groups={groups}",
                                std::process::id()
                            )),
                        }
                    });
                });
            }

            if selftest {
                let test_handle = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(900));
                    let deadline = Instant::now() + Duration::from_secs(5);
                    loop {
                        let calls = test_handle
                            .state::<PanelState>()
                            .sample_calls
                            .load(Ordering::SeqCst);
                        if calls > 0 || Instant::now() >= deadline {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(80));
                    }
                    std::thread::sleep(Duration::from_millis(700));
                    let (calls, listeners, groups) = {
                        let state = test_handle.state::<PanelState>();
                        (
                            state.sample_calls.load(Ordering::SeqCst),
                            state.last_listeners.load(Ordering::SeqCst),
                            state.last_groups.load(Ordering::SeqCst),
                        )
                    };
                    let panel_visible = test_handle
                        .get_webview_window(PANEL_LABEL)
                        .and_then(|window| window.is_visible().ok())
                        .unwrap_or(false);
                    let tray_present = test_handle.tray_by_id(TRAY_ID).is_some();
                    // WebView 没起来（sampleCalls == 0）或面板没显示都算失败，退出码非 0。
                    let ok = calls > 0 && panel_visible;
                    emit_log(&format!(
                        "[soul-port] selftest: {{\"ok\":{ok},\"tray\":{tray_present},\"panel\":{panel_visible},\"webLoaded\":{},\"sampleCalls\":{calls},\"listeners\":{listeners},\"groups\":{groups},\"version\":\"{VERSION}\",\"pid\":{}}}",
                        calls > 0,
                        std::process::id()
                    ));
                    test_handle.exit(if ok { 0 } else { 1 });
                });
            }

            Ok(())
        })
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(err) => {
            let message = format!(
                "SoulPort 启动失败：{err}\n\n如果本机缺少 Microsoft Edge WebView2 Runtime，请安装后重试：\nhttps://developer.microsoft.com/microsoft-edge/webview2/\n\nWindows 11 自带 WebView2；Windows 10 通常随 Edge 已安装。"
            );
            eprintln!("{message}");
            show_startup_error(&message);
            std::process::exit(1);
        }
    };

    app.run(|_handle, event| {
        if let tauri::RunEvent::Exit = event {
            // 退出前不做额外采样，也不写端口信息。
        }
    });
}
