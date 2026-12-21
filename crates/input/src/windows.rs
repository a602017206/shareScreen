//! Windows 平台输入适配：Raw Input（相对鼠标位移）+ LL Hook 拦截/按键 + SendInput 注入 + 多显示器枚举。

use std::collections::BTreeSet;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};

use sharescreen_proto::input::{InputKind, LogicalKey, MouseButton};
use sharescreen_proto::{DisplayInfo, PlatformStatus};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RID_INPUT, RIDEV_INPUTSINK, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CallNextHookEx, ClipCursor, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HHOOK,
    HWND_MESSAGE, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
    PostThreadMessageW, RegisterClassW, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetCursorPos, SetWindowsHookExW,
    ShowCursor, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_INPUT,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSW, XBUTTON1,
};

use crate::keymap::{from_windows_vk, is_windows_extended_vk, to_windows_vk};
use crate::{CaptureCallback, InputError};

const INJECT_EXTRA_INFO: usize = 0x5353_494E;
const WHEEL_DELTA_BASE: f64 = 120.0;

struct HookContext {
    handler: CaptureCallback,
    cursor_hidden: AtomicBool,
}

static ACTIVE_CONTEXT: OnceLock<Mutex<Option<Box<HookContext>>>> = OnceLock::new();

fn context_slot() -> &'static Mutex<Option<Box<HookContext>>> {
    ACTIVE_CONTEXT.get_or_init(|| Mutex::new(None))
}

struct RunningHook {
    thread_id: u32,
    thread: JoinHandle<()>,
}

#[derive(Default)]
struct InjectState {
    buttons_down: BTreeSet<MouseButton>,
    mods_down: BTreeSet<LogicalKey>,
    cursor_hidden: bool,
}

/// Windows 键鼠捕获与注入后端。
pub struct PlatformInput {
    running: Mutex<Option<RunningHook>>,
    inject_state: Mutex<InjectState>,
}

impl PlatformInput {
    /// 创建 Windows 输入后端实例。
    #[must_use]
    pub fn new() -> Self {
        Self {
            running: Mutex::new(None),
            inject_state: Mutex::new(InjectState::default()),
        }
    }

    /// 通过 `EnumDisplayMonitors` 枚举当前活跃显示器（主显示器排在首位）。
    pub(crate) fn displays(&self) -> Vec<DisplayInfo> {
        let mut list: Vec<DisplayInfo> = Vec::new();
        let ptr = (&raw mut list).cast::<std::ffi::c_void>();
        // SAFETY: `monitor_enum_proc` 仅在本次同步 `EnumDisplayMonitors` 调用期间把显示器信息写入 `list`。
        let ok = unsafe {
            EnumDisplayMonitors(null_mut(), null(), Some(monitor_enum_proc), ptr as isize)
        };
        if ok == 0 || list.is_empty() {
            let (w, h) = self.screen_size();
            return vec![DisplayInfo {
                id: 0,
                width: w.round() as u32,
                height: h.round() as u32,
                origin_x: 0,
                origin_y: 0,
                scale_factor_milli: 1000,
                primary: true,
            }];
        }
        list.sort_by_key(|d| !d.primary);
        list
    }

    /// 返回主显示器尺寸（像素）。
    pub(crate) fn screen_size(&self) -> (f64, f64) {
        // SAFETY: `GetSystemMetrics` 为线程安全的系统指标查询函数。
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        (
            if w > 0 { f64::from(w) } else { 1920.0 },
            if h > 0 { f64::from(h) } else { 1080.0 },
        )
    }

    /// 启动 Raw Input 窗口与 LL Hook 专用消息线程。
    pub(crate) fn start_capture(&self, handler: CaptureCallback) -> Result<(), InputError> {
        let mut guard = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_some() {
            return Ok(());
        }

        {
            let mut slot = context_slot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = Some(Box::new(HookContext {
                handler,
                cursor_hidden: AtomicBool::new(false),
            }));
        }

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, InputError>>(1);
        let thread = thread::Builder::new()
            .name("sharescreen-win-input".to_owned())
            .spawn(move || run_hook_thread(ready_tx))
            .map_err(|e| InputError::Platform(format!("创建 Windows 输入线程失败: {e}")))?;

        match ready_rx.recv() {
            Ok(Ok(thread_id)) => {
                *guard = Some(RunningHook { thread_id, thread });
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = thread.join();
                let mut slot = context_slot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = None;
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                let mut slot = context_slot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = None;
                Err(InputError::Platform("Windows 输入线程异常退出".to_owned()))
            }
        }
    }

    /// 停止 Windows 钩子消息循环并恢复光标显示/解除裁剪。
    pub(crate) fn stop_capture(&self) {
        let running = {
            let mut guard = self
                .running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.take()
        };
        if let Some(running) = running {
            // SAFETY: 向钩子专用消息线程投递 `WM_QUIT` 并等待其摘除钩子与销毁隐藏窗口后退出。
            unsafe {
                PostThreadMessageW(running.thread_id, WM_QUIT, 0, 0);
            }
            let _ = running.thread.join();
        }
        self.set_cursor_hidden(false);
        let mut slot = context_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = None;
    }

    /// 远程焦点期间隐藏并固定光标在主屏中心附近（配合 Raw Input 继续获取无限相对位移）。
    pub(crate) fn set_cursor_hidden(&self, hidden: bool) {
        let mut st = self
            .inject_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.cursor_hidden == hidden {
            return;
        }
        st.cursor_hidden = hidden;

        if let Some(ctx) = context_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            ctx.cursor_hidden.store(hidden, Ordering::SeqCst);
        }

        // SAFETY: `ShowCursor` / `ClipCursor` / `SetCursorPos` 控制本机光标显隐与约束区域。
        unsafe {
            if hidden {
                let (w, h) = self.screen_size();
                let cx = (w / 2.0).round() as i32;
                let cy = (h / 2.0).round() as i32;
                let _ = SetCursorPos(cx, cy);
                let clip = RECT {
                    left: cx,
                    top: cy,
                    right: cx + 1,
                    bottom: cy + 1,
                };
                let _ = ClipCursor(&raw const clip);
                let _ = ShowCursor(0);
            } else {
                let _ = ClipCursor(null());
                let _ = ShowCursor(1);
            }
        }
    }

    /// 将本机光标移动至指定像素坐标并解除裁剪。
    pub(crate) fn warp_cursor(&self, x: f64, y: f64) {
        self.set_cursor_hidden(false);
        // SAFETY: `SetCursorPos` 接收整数屏幕像素坐标。
        unsafe {
            let _ = SetCursorPos(x.round() as i32, y.round() as i32);
        }
    }

    /// 通过 `SendInput` 将逻辑输入事件注入 Windows（支持虚拟桌面多屏与扩展键）。
    pub(crate) fn inject(&self, kind: &InputKind) -> Result<(), InputError> {
        let mut st = self
            .inject_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        match *kind {
            InputKind::MoveRel { dx, dy } => {
                send_mouse(dx.round() as i32, dy.round() as i32, 0, MOUSEEVENTF_MOVE)?;
            }
            InputKind::MoveAbs { x, y, norm } | InputKind::FocusEnter { x, y, norm } => {
                let (vx, vy, vw, vh) = virtual_desktop_bounds();
                let (px, py) = if norm {
                    let (sw, sh) = self.screen_size();
                    (x * sw, y * sh)
                } else {
                    (x, y)
                };
                let ax = (((px - vx) * 65535.0) / vw.max(1.0))
                    .round()
                    .clamp(0.0, 65535.0) as i32;
                let ay = (((py - vy) * 65535.0) / vh.max(1.0))
                    .round()
                    .clamp(0.0, 65535.0) as i32;
                send_mouse(
                    ax,
                    ay,
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                )?;
            }
            InputKind::Button { button, down } => {
                if down {
                    st.buttons_down.insert(button);
                } else {
                    st.buttons_down.remove(&button);
                }
                let (flags, data) = win_mouse_button(button, down);
                send_mouse(0, 0, data, flags)?;
            }
            InputKind::Wheel { dx, dy } => {
                if dy != 0.0 {
                    let delta = (dy * WHEEL_DELTA_BASE).round() as i32;
                    send_mouse(0, 0, delta as u32, MOUSEEVENTF_WHEEL)?;
                }
                if dx != 0.0 {
                    let delta = (dx * WHEEL_DELTA_BASE).round() as i32;
                    send_mouse(0, 0, delta as u32, MOUSEEVENTF_HWHEEL)?;
                }
            }
            InputKind::Key { code, down } => {
                if code.is_modifier() || code == LogicalKey::CapsLock {
                    if down {
                        st.mods_down.insert(code);
                    } else {
                        st.mods_down.remove(&code);
                    }
                }
                let Some(vk) = to_windows_vk(code) else {
                    return Ok(());
                };
                send_key(vk, down)?;
            }
            InputKind::FocusLeave => {
                let leftover_buttons: Vec<MouseButton> = st.buttons_down.iter().copied().collect();
                st.buttons_down.clear();
                for btn in leftover_buttons {
                    let (flags, data) = win_mouse_button(btn, false);
                    let _ = send_mouse(0, 0, data, flags);
                }
                let leftover_mods: Vec<LogicalKey> = st.mods_down.iter().copied().collect();
                st.mods_down.clear();
                for key in leftover_mods {
                    if let Some(vk) = to_windows_vk(key) {
                        let _ = send_key(vk, false);
                    }
                }
            }
        }
        Ok(())
    }
}

fn virtual_desktop_bounds() -> (f64, f64, f64, f64) {
    // SAFETY: `GetSystemMetrics` 为线程安全的虚拟桌面坐标查询。
    unsafe {
        let vx = f64::from(GetSystemMetrics(SM_XVIRTUALSCREEN));
        let vy = f64::from(GetSystemMetrics(SM_YVIRTUALSCREEN));
        let vw = f64::from(GetSystemMetrics(SM_CXVIRTUALSCREEN));
        let vh = f64::from(GetSystemMetrics(SM_CYVIRTUALSCREEN));
        (
            vx,
            vy,
            if vw > 0.0 { vw } else { 1920.0 },
            if vh > 0.0 { vh } else { 1080.0 },
        )
    }
}

const fn win_mouse_button(button: MouseButton, down: bool) -> (u32, u32) {
    match (button, down) {
        (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::X1, true) => (MOUSEEVENTF_XDOWN, u32::from(XBUTTON1)),
        (MouseButton::X1, false) => (MOUSEEVENTF_XUP, u32::from(XBUTTON1)),
        (MouseButton::X2, true) => (MOUSEEVENTF_XDOWN, 2),
        (MouseButton::X2, false) => (MOUSEEVENTF_XUP, 2),
    }
}

fn send_mouse(dx: i32, dy: i32, mouse_data: u32, flags: u32) -> Result<(), InputError> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECT_EXTRA_INFO,
            },
        },
    };
    // SAFETY: `input` 是标准栈上 `INPUT` 结构体，长度为 `size_of::<INPUT>()`。
    let sent = unsafe { SendInput(1, &raw const input, size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(InputError::Platform(
            "SendInput 注入鼠标事件失败".to_owned(),
        ));
    }
    Ok(())
}

fn send_key(vk: u16, down: bool) -> Result<(), InputError> {
    // SAFETY: `MapVirtualKeyW` 查询硬件扫描码无副作用。
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u16 };
    let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
    if is_windows_extended_vk(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECT_EXTRA_INFO,
            },
        },
    };
    // SAFETY: `input` 是标准栈上 `INPUT` 结构体，长度为 `size_of::<INPUT>()`。
    let sent = unsafe { SendInput(1, &raw const input, size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(InputError::Platform(
            "SendInput 注入键盘事件失败".to_owned(),
        ));
    }
    Ok(())
}

fn run_hook_thread(ready_tx: mpsc::SyncSender<Result<u32, InputError>>) {
    // SAFETY: 本函数运行在专用 Windows 消息循环线程，负责创建隐藏消息窗口、注册 Raw Input 与安装/摘除 LL Hooks。
    unsafe {
        let tid = GetCurrentThreadId();
        let hinst = GetModuleHandleW(null());

        let class_name: Vec<u16> = "shareScreenRawInput\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(raw_input_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&raw const wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            let _ = ready_tx.send(Err(InputError::Platform(
                "创建 Raw Input 消息窗口失败".to_owned(),
            )));
            return;
        }

        // 注册后台鼠标 Raw Input（HID Generic Desktop Mouse: usage_page=1, usage=2）。
        let rid = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x02,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&raw const rid, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            DestroyWindow(hwnd);
            let _ = ready_tx.send(Err(InputError::Platform(
                "注册 Raw Input 鼠标设备失败".to_owned(),
            )));
            return;
        }

        let mouse_hook: HHOOK = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hinst, 0);
        if mouse_hook.is_null() {
            DestroyWindow(hwnd);
            let _ = ready_tx.send(Err(InputError::Platform("安装鼠标 LL 钩子失败".to_owned())));
            return;
        }

        let key_hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hinst, 0);
        if key_hook.is_null() {
            UnhookWindowsHookEx(mouse_hook);
            DestroyWindow(hwnd);
            let _ = ready_tx.send(Err(InputError::Platform("安装键盘 LL 钩子失败".to_owned())));
            return;
        }

        let _ = ready_tx.send(Ok(tid));

        let mut msg: MSG = zeroed();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }

        UnhookWindowsHookEx(key_hook);
        UnhookWindowsHookEx(mouse_hook);
        DestroyWindow(hwnd);
    }
}

/// # Safety
/// 由 Windows `EnumDisplayMonitors` 同步调用，`lparam` 为 `&mut Vec<DisplayInfo>` 指针。
unsafe extern "system" fn monitor_enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    if lparam == 0 {
        return 1;
    }
    // SAFETY: `lparam` 由 `displays()` 同步传入且指向有效 `Vec<DisplayInfo>`。
    let list = unsafe { &mut *(lparam as *mut Vec<DisplayInfo>) };
    // SAFETY: `MONITORINFO` 填充 `cbSize` 后调用 `GetMonitorInfoW`。
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    // SAFETY: `hmon` 由系统传入，`info` 已初始化 `cbSize`。
    if unsafe { GetMonitorInfoW(hmon, &raw mut info) } != 0 {
        let r = info.rcMonitor;
        let w = (r.right - r.left).max(1) as u32;
        let h = (r.bottom - r.top).max(1) as u32;
        list.push(DisplayInfo {
            id: list.len() as u32,
            width: w,
            height: h,
            origin_x: r.left,
            origin_y: r.top,
            scale_factor_milli: 1000,
            primary: (info.dwFlags & 1) != 0,
        });
    }
    1
}

/// # Safety
/// 隐藏消息窗口过程，处理 `WM_INPUT` 读取硬件相对鼠标增量。
unsafe extern "system" fn raw_input_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_INPUT {
        let mut size: u32 = 0;
        // SAFETY: 第一次调用查询 `RAWINPUT` 缓冲区大小，第二次读取实际结构体。
        unsafe {
            GetRawInputData(
                lparam as HRAWINPUT,
                RID_INPUT,
                null_mut(),
                &raw mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if size > 0 && size as usize <= 512 {
                let mut buf = [0u8; 512];
                if GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    buf.as_mut_ptr().cast(),
                    &raw mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                ) == size
                {
                    let raw = &*(buf.as_ptr().cast::<RAWINPUT>());
                    // `RIM_TYPEMOUSE == 0` 且相对移动（非 MOUSE_MOVE_ABSOLUTE）。
                    if raw.header.dwType == 0
                        && (raw.data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE as u16) == 0
                    {
                        let dx = f64::from(raw.data.mouse.lLastX);
                        let dy = f64::from(raw.data.mouse.lLastY);
                        if dx != 0.0 || dy != 0.0 {
                            let mut pt = POINT { x: 0, y: 0 };
                            let _ = GetCursorPos(&raw mut pt);
                            if let Some(ctx) = context_slot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .as_ref()
                            {
                                let _ = (ctx.handler)(
                                    InputKind::MoveRel { dx, dy },
                                    f64::from(pt.x),
                                    f64::from(pt.y),
                                );
                            }
                        }
                    }
                }
            }
        }
        return 0;
    }
    // SAFETY: 其他窗口消息交由系统默认处理。
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// # Safety
/// Windows `WH_MOUSE_LL` 回调：过滤注入事件，在远程焦点期间抑制本地鼠标移动并转发按键/滚轮。
unsafe extern "system" fn mouse_hook_proc(n_code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if n_code < 0 || lparam == 0 {
        // SAFETY: `n_code < 0` 必须透传给下一钩子。
        return unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) };
    }
    // SAFETY: `n_code >= 0` 时 `lparam` 指向有效的 `MSLLHOOKSTRUCT`。
    let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
    if (info.flags & LLMHF_INJECTED) != 0 || info.dwExtraInfo == INJECT_EXTRA_INFO {
        // SAFETY: 跳过注入事件防回环。
        return unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) };
    }

    let msg = wparam as u32;
    if msg == WM_MOUSEMOVE {
        // 移动增量已由 Raw Input 读取，此处仅在远程焦点期间抑制本机光标移动。
        let suppress = context_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|ctx| ctx.cursor_hidden.load(Ordering::SeqCst));
        if suppress {
            return 1;
        }
        // SAFETY: 放行本机鼠标移动。
        return unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) };
    }

    let kind = match msg {
        WM_LBUTTONDOWN => Some(InputKind::Button {
            button: MouseButton::Left,
            down: true,
        }),
        WM_LBUTTONUP => Some(InputKind::Button {
            button: MouseButton::Left,
            down: false,
        }),
        WM_RBUTTONDOWN => Some(InputKind::Button {
            button: MouseButton::Right,
            down: true,
        }),
        WM_RBUTTONUP => Some(InputKind::Button {
            button: MouseButton::Right,
            down: false,
        }),
        WM_MBUTTONDOWN => Some(InputKind::Button {
            button: MouseButton::Middle,
            down: true,
        }),
        WM_MBUTTONUP => Some(InputKind::Button {
            button: MouseButton::Middle,
            down: false,
        }),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let xbtn = ((info.mouseData >> 16) & 0xFFFF) as u16;
            let button = if xbtn == XBUTTON1 {
                MouseButton::X1
            } else {
                MouseButton::X2
            };
            Some(InputKind::Button {
                button,
                down: msg == WM_XBUTTONDOWN,
            })
        }
        WM_MOUSEWHEEL => {
            let delta = ((info.mouseData >> 16) as i16) as f64 / WHEEL_DELTA_BASE;
            Some(InputKind::Wheel { dx: 0.0, dy: delta })
        }
        WM_MOUSEHWHEEL => {
            let delta = ((info.mouseData >> 16) as i16) as f64 / WHEEL_DELTA_BASE;
            Some(InputKind::Wheel { dx: delta, dy: 0.0 })
        }
        _ => None,
    };

    if let Some(ev) = kind {
        let suppress = context_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|ctx| (ctx.handler)(ev, f64::from(info.pt.x), f64::from(info.pt.y)));
        if suppress {
            return 1;
        }
    }

    // SAFETY: 透传未被抑制的鼠标事件。
    unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) }
}

/// # Safety
/// Windows `WH_KEYBOARD_LL` 回调：过滤注入按键，映射 VK 到逻辑键并按需抑制。
unsafe extern "system" fn keyboard_hook_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if n_code < 0 || lparam == 0 {
        // SAFETY: `n_code < 0` 必须透传。
        return unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) };
    }
    // SAFETY: `n_code >= 0` 时 `lparam` 指向有效的 `KBDLLHOOKSTRUCT`。
    let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
    if (info.flags & LLKHF_INJECTED) != 0 || info.dwExtraInfo == INJECT_EXTRA_INFO {
        // SAFETY: 跳过注入按键防回环。
        return unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) };
    }

    let msg = wparam as u32;
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if (down || up)
        && let Some(code) = from_windows_vk(info.vkCode as u16)
    {
        // SAFETY: 查询当前光标位置用于辅助上下文。
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            let _ = GetCursorPos(&raw mut pt);
        }
        let suppress = context_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|ctx| {
                (ctx.handler)(
                    InputKind::Key { code, down },
                    f64::from(pt.x),
                    f64::from(pt.y),
                )
            });
        if suppress {
            return 1;
        }
    }

    // SAFETY: 透传未被抑制的键盘事件。
    unsafe { CallNextHookEx(null_mut(), n_code, wparam, lparam) }
}

/// 返回 Windows 平台能力态势（R3 已就绪）。
pub(crate) fn platform_status() -> PlatformStatus {
    PlatformStatus {
        os: "Windows".to_owned(),
        supported: true,
        input_ready: true,
        drag_drop_ready: false,
        message: "Windows Raw Input + LL Hook 捕获与 SendInput 虚拟桌面注入已就绪（注：高权限管理员窗口受系统 UIPI 隔离限制）。"
            .to_owned(),
    }
}

/// Windows 标准桌面会话下无需前置权限弹窗（管理员窗口受 UIPI 限制）。
pub(crate) fn check_permission() -> String {
    String::new()
}

pub(crate) fn prompt_permission() {}
