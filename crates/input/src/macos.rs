//! macOS 平台输入适配：`CGEventTap` 捕获、`CGEventPost` 注入、多显示器枚举与光标隐藏解耦。

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::process::Command;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread::{self, JoinHandle};

use sharescreen_proto::input::{InputKind, LogicalKey, MouseButton};
use sharescreen_proto::{DisplayInfo, PlatformStatus};

use crate::keymap::{from_macos_keycode, to_macos_keycode};
use crate::{CaptureCallback, InputError};

type CGEventRef = *mut c_void;
type CGEventTapProxy = *mut c_void;
type CGEventSourceRef = *mut c_void;
type CFMachPortRef = *mut c_void;
type CFRunLoopSourceRef = *mut c_void;
type CFRunLoopRef = *mut c_void;
type CFTypeRef = *const c_void;
type CGDirectDisplayID = u32;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

const K_CG_SESSION_EVENT_TAP: u32 = 1;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_SCROLL_EVENT_UNIT_LINE: u32 = 1;
const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: i32 = 1;

const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const K_CG_EVENT_RIGHT_MOUSE_DRAGGED: u32 = 7;
const K_CG_EVENT_KEY_DOWN: u32 = 10;
const K_CG_EVENT_KEY_UP: u32 = 11;
const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
const K_CG_EVENT_SCROLL_WHEEL: u32 = 22;
const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
const K_CG_EVENT_OTHER_MOUSE_DRAGGED: u32 = 27;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

const K_CG_EVENT_SOURCE_USER_DATA: u32 = 42;
const K_CG_MOUSE_EVENT_DELTA_X: u32 = 4;
const K_CG_MOUSE_EVENT_DELTA_Y: u32 = 5;
const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
const K_CG_SCROLL_WHEEL_EVENT_DELTA_AXIS_1: u32 = 11;
const K_CG_SCROLL_WHEEL_EVENT_DELTA_AXIS_2: u32 = 12;

const K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT: u64 = 0x0001_0000;
const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

/// 用于识别本应用通过 `CGEventPost` 注入的事件，避免被自身 Tap 再次捕获。
const INJECT_USER_DATA_MAGIC: i64 = 0x5353_494E;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFAllocatorDefault: CFTypeRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFRunLoopCommonModes: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    static kAXTrustedCheckOptionPrompt: CFTypeRef;

    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: *const u8,
        value_callbacks: *const u8,
    ) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFTypeRef);
    fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFTypeRef);
    fn CFMachPortCreateRunLoopSource(
        allocator: CFTypeRef,
        port: CFMachPortRef,
        order: isize,
    ) -> CFRunLoopSourceRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> i32;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayPixelsWide(display: CGDirectDisplayID) -> usize;
    fn CGDisplayHideCursor(display: CGDirectDisplayID) -> i32;
    fn CGDisplayShowCursor(display: CGDirectDisplayID) -> i32;
    fn CGWarpMouseCursorPosition(new_cursor_position: CGPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: bool) -> i32;

    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventCreate(source: CGEventSourceRef) -> CGEventRef;
    fn CGEventCreateMouseEvent(
        source: CGEventSourceRef,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(
        source: CGEventSourceRef,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        ...
    ) -> CGEventRef;
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventGetDoubleValueField(event: CGEventRef, field: u32) -> f64;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: unsafe extern "C" fn(CGEventTapProxy, u32, CGEventRef, *mut c_void) -> CGEventRef,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

struct TapContext {
    handler: CaptureCallback,
    last_flags: AtomicU64,
    tap_ptr: Mutex<Option<usize>>,
}

struct RunningTap {
    run_loop: usize,
    thread: JoinHandle<()>,
}

#[derive(Default)]
struct InjectState {
    buttons_down: BTreeSet<MouseButton>,
    mods_down: BTreeSet<LogicalKey>,
    cursor_hidden: bool,
}

/// macOS 键鼠捕获与注入后端。
pub struct PlatformInput {
    tap: Mutex<Option<RunningTap>>,
    inject_state: Mutex<InjectState>,
    cursor_hidden: AtomicBool,
}

impl PlatformInput {
    /// 创建 macOS 输入后端实例。
    #[must_use]
    pub fn new() -> Self {
        Self {
            tap: Mutex::new(None),
            inject_state: Mutex::new(InjectState::default()),
            cursor_hidden: AtomicBool::new(false),
        }
    }

    /// 枚举当前活跃显示器列表，主显示器排在首位。
    pub(crate) fn displays(&self) -> Vec<DisplayInfo> {
        let mut ids = [0u32; 16];
        let mut count: u32 = 0;
        // SAFETY: `ids` 缓冲区长度为 16，`max_displays` 为 16，不会越界写入。
        let err = unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) };
        if err != 0 || count == 0 {
            return vec![DisplayInfo::default_primary()];
        }
        // SAFETY: `CGMainDisplayID` 为无参数线程安全查询。
        let main_id = unsafe { CGMainDisplayID() };
        let mut list = Vec::with_capacity(count as usize);
        for &id in &ids[..(count as usize).min(ids.len())] {
            // SAFETY: `id` 来自 `CGGetActiveDisplayList` 返回的有效显示 ID。
            let (bounds, px_wide) = unsafe { (CGDisplayBounds(id), CGDisplayPixelsWide(id)) };
            let logical_w = bounds.size.width.max(1.0);
            let scale = ((px_wide as f64 / logical_w) * 1000.0).round().max(1000.0) as u32;
            list.push(DisplayInfo {
                id,
                width: bounds.size.width.round().max(1.0) as u32,
                height: bounds.size.height.round().max(1.0) as u32,
                origin_x: bounds.origin.x.round() as i32,
                origin_y: bounds.origin.y.round() as i32,
                scale_factor_milli: scale,
                primary: id == main_id,
            });
        }
        list.sort_by_key(|d| !d.primary);
        if list.is_empty() {
            list.push(DisplayInfo::default_primary());
        }
        list
    }

    /// 返回主显示器逻辑尺寸（点）。
    pub(crate) fn screen_size(&self) -> (f64, f64) {
        let primary = self
            .displays()
            .into_iter()
            .next()
            .unwrap_or_else(DisplayInfo::default_primary);
        (f64::from(primary.width), f64::from(primary.height))
    }

    /// 启动全局 `CGEventTap` 捕获（运行在专用 OS 线程的 `CFRunLoop` 中）。
    pub(crate) fn start_capture(&self, handler: CaptureCallback) -> Result<(), InputError> {
        let mut guard = self
            .tap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_some() {
            return Ok(());
        }
        if !is_accessibility_trusted() {
            return Err(InputError::PermissionDenied(check_permission()));
        }

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<usize, InputError>>(1);
        let thread = thread::Builder::new()
            .name("sharescreen-cgeventtap".to_owned())
            .spawn(move || run_tap_thread(handler, ready_tx))
            .map_err(|e| InputError::Platform(format!("创建事件捕获线程失败: {e}")))?;

        match ready_rx.recv() {
            Ok(Ok(run_loop)) => {
                *guard = Some(RunningTap { run_loop, thread });
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(InputError::Platform("事件捕获线程异常退出".to_owned()))
            }
        }
    }

    /// 停止 `CGEventTap` 并等待专用线程退出，同时恢复光标显示与关联。
    pub(crate) fn stop_capture(&self) {
        let running = {
            let mut guard = self
                .tap
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.take()
        };
        if let Some(running) = running {
            // SAFETY: `running.run_loop` 是正在运行 `CFRunLoopRun` 的有效指针；
            // 若 RunLoop 已提前退出，`CFRunLoopStop` 也是线程安全的空操作，且后续立即 `join` 等待线程结束。
            unsafe {
                CFRunLoopStop(running.run_loop as CFRunLoopRef);
            }
            let _ = running.thread.join();
        }
        self.set_cursor_hidden(false);
    }

    /// 远程焦点期间隐藏并解耦本机光标，切回本机时恢复显示与鼠标关联。
    pub(crate) fn set_cursor_hidden(&self, hidden: bool) {
        let prev = self.cursor_hidden.swap(hidden, Ordering::SeqCst);
        if prev == hidden {
            return;
        }
        {
            let mut st = self
                .inject_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.cursor_hidden = hidden;
        }
        // SAFETY: `CGMainDisplayID` 返回主屏 ID；`CGAssociateMouseAndMouseCursorPosition` 与
        // `CGDisplayHideCursor`/`CGDisplayShowCursor` 均为 CoreGraphics 公开线程安全 API。
        unsafe {
            let main = CGMainDisplayID();
            if hidden {
                let _ = CGAssociateMouseAndMouseCursorPosition(false);
                let _ = CGDisplayHideCursor(main);
            } else {
                let _ = CGDisplayShowCursor(main);
                let _ = CGAssociateMouseAndMouseCursorPosition(true);
            }
        }
    }

    /// 将本机光标移动至指定像素/点坐标并确保鼠标与光标关联。
    pub(crate) fn warp_cursor(&self, x: f64, y: f64) {
        self.set_cursor_hidden(false);
        // SAFETY: CoreGraphics 光标定位与关联恢复无指针参数。
        unsafe {
            let _ = CGWarpMouseCursorPosition(CGPoint { x, y });
            let _ = CGAssociateMouseAndMouseCursorPosition(true);
        }
    }

    /// 将逻辑输入事件注入本机 macOS 系统队列（带 `INJECT_USER_DATA_MAGIC` 防回环）。
    pub(crate) fn inject(&self, kind: &InputKind) -> Result<(), InputError> {
        let (screen_w, screen_h) = self.screen_size();
        let mut st = self
            .inject_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        match *kind {
            InputKind::MoveRel { dx, dy } => {
                let mut cur = current_cursor_location();
                cur.x = (cur.x + dx).clamp(0.0, screen_w - 1.0);
                cur.y = (cur.y + dy).clamp(0.0, screen_h - 1.0);
                let (ev_type, btn) = dragged_event_type(&st.buttons_down);
                post_mouse_event(ev_type, cur, btn, flags_from_mods(&st.mods_down))?;
            }
            InputKind::MoveAbs { x, y, norm } | InputKind::FocusEnter { x, y, norm } => {
                let px = if norm { x * screen_w } else { x }.clamp(0.0, screen_w - 1.0);
                let py = if norm { y * screen_h } else { y }.clamp(0.0, screen_h - 1.0);
                let (ev_type, btn) = dragged_event_type(&st.buttons_down);
                post_mouse_event(
                    ev_type,
                    CGPoint { x: px, y: py },
                    btn,
                    flags_from_mods(&st.mods_down),
                )?;
            }
            InputKind::Button { button, down } => {
                if down {
                    st.buttons_down.insert(button);
                } else {
                    st.buttons_down.remove(&button);
                }
                let cur = current_cursor_location();
                let (ev_type, cg_btn) = mouse_button_event(button, down);
                post_mouse_event(ev_type, cur, cg_btn, flags_from_mods(&st.mods_down))?;
            }
            InputKind::Wheel { dx, dy } => {
                // SAFETY: `CGEventCreateScrollWheelEvent` 传入行单位与 2 轴整数增量；随后立即释放。
                unsafe {
                    let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
                    let ev = CGEventCreateScrollWheelEvent(
                        src,
                        K_CG_SCROLL_EVENT_UNIT_LINE,
                        2,
                        dy.round() as i32,
                        dx.round() as i32,
                    );
                    if !src.is_null() {
                        CFRelease(src);
                    }
                    if ev.is_null() {
                        return Err(InputError::Platform("创建滚轮事件失败".to_owned()));
                    }
                    CGEventSetIntegerValueField(
                        ev,
                        K_CG_EVENT_SOURCE_USER_DATA,
                        INJECT_USER_DATA_MAGIC,
                    );
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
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
                let Some(mac_code) = to_macos_keycode(code) else {
                    return Ok(());
                };
                let flags = flags_from_mods(&st.mods_down);
                // SAFETY: 创建并注入键盘事件，附加当前修饰键 flags 与防回环标记后立即释放。
                unsafe {
                    let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
                    let ev = CGEventCreateKeyboardEvent(src, mac_code, down);
                    if !src.is_null() {
                        CFRelease(src);
                    }
                    if ev.is_null() {
                        return Err(InputError::Platform("创建键盘事件失败".to_owned()));
                    }
                    CGEventSetFlags(ev, flags);
                    CGEventSetIntegerValueField(
                        ev,
                        K_CG_EVENT_SOURCE_USER_DATA,
                        INJECT_USER_DATA_MAGIC,
                    );
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            }
            InputKind::FocusLeave => {
                // 弹起全部残留修饰键与鼠标键，防止焦点切走后卡键。
                let cur = current_cursor_location();
                let leftover_buttons: Vec<MouseButton> = st.buttons_down.iter().copied().collect();
                st.buttons_down.clear();
                for btn in leftover_buttons {
                    let (ev_type, cg_btn) = mouse_button_event(btn, false);
                    let _ = post_mouse_event(ev_type, cur, cg_btn, 0);
                }
                let leftover_mods: Vec<LogicalKey> = st.mods_down.iter().copied().collect();
                st.mods_down.clear();
                for key in leftover_mods {
                    if let Some(mac_code) = to_macos_keycode(key) {
                        // SAFETY: 焦点离开清理，释放残留修饰键并立即释放 CF 对象。
                        unsafe {
                            let ev = CGEventCreateKeyboardEvent(null_mut(), mac_code, false);
                            if !ev.is_null() {
                                CGEventSetIntegerValueField(
                                    ev,
                                    K_CG_EVENT_SOURCE_USER_DATA,
                                    INJECT_USER_DATA_MAGIC,
                                );
                                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                                CFRelease(ev);
                            }
                        }
                    }
                }
            }
        }

        Ok(())
    }
}

fn current_cursor_location() -> CGPoint {
    // SAFETY: 传 null 创建空事件读取当前系统光标坐标，并立即释放。
    unsafe {
        let ev = CGEventCreate(null_mut());
        if ev.is_null() {
            return CGPoint { x: 0.0, y: 0.0 };
        }
        let loc = CGEventGetLocation(ev);
        CFRelease(ev);
        loc
    }
}

fn post_mouse_event(ev_type: u32, pos: CGPoint, button: u32, flags: u64) -> Result<(), InputError> {
    // SAFETY: 创建并注入鼠标事件，附加当前修饰键 flags 与防回环标记后释放所有权。
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
        let ev = CGEventCreateMouseEvent(src, ev_type, pos, button);
        if !src.is_null() {
            CFRelease(src);
        }
        if ev.is_null() {
            return Err(InputError::Platform("创建鼠标事件失败".to_owned()));
        }
        if flags != 0 {
            CGEventSetFlags(ev, flags);
        }
        CGEventSetIntegerValueField(ev, K_CG_EVENT_SOURCE_USER_DATA, INJECT_USER_DATA_MAGIC);
        CGEventPost(K_CG_HID_EVENT_TAP, ev);
        CFRelease(ev);
    }
    Ok(())
}

fn dragged_event_type(buttons: &BTreeSet<MouseButton>) -> (u32, u32) {
    if buttons.contains(&MouseButton::Left) {
        (K_CG_EVENT_LEFT_MOUSE_DRAGGED, 0)
    } else if buttons.contains(&MouseButton::Right) {
        (K_CG_EVENT_RIGHT_MOUSE_DRAGGED, 1)
    } else if buttons.contains(&MouseButton::Middle) {
        (K_CG_EVENT_OTHER_MOUSE_DRAGGED, 2)
    } else {
        (K_CG_EVENT_MOUSE_MOVED, 0)
    }
}

const fn mouse_button_event(button: MouseButton, down: bool) -> (u32, u32) {
    match (button, down) {
        (MouseButton::Left, true) => (K_CG_EVENT_LEFT_MOUSE_DOWN, 0),
        (MouseButton::Left, false) => (K_CG_EVENT_LEFT_MOUSE_UP, 0),
        (MouseButton::Right, true) => (K_CG_EVENT_RIGHT_MOUSE_DOWN, 1),
        (MouseButton::Right, false) => (K_CG_EVENT_RIGHT_MOUSE_UP, 1),
        (MouseButton::Middle, true) => (K_CG_EVENT_OTHER_MOUSE_DOWN, 2),
        (MouseButton::Middle, false) => (K_CG_EVENT_OTHER_MOUSE_UP, 2),
        (MouseButton::X1 | MouseButton::X2, true) => (K_CG_EVENT_OTHER_MOUSE_DOWN, 3),
        (MouseButton::X1 | MouseButton::X2, false) => (K_CG_EVENT_OTHER_MOUSE_UP, 3),
    }
}

fn flags_from_mods(mods: &BTreeSet<LogicalKey>) -> u64 {
    let mut flags = 0u64;
    if mods.contains(&LogicalKey::Shift) {
        flags |= K_CG_EVENT_FLAG_MASK_SHIFT;
    }
    if mods.contains(&LogicalKey::Control) {
        flags |= K_CG_EVENT_FLAG_MASK_CONTROL;
    }
    if mods.contains(&LogicalKey::Option) {
        flags |= K_CG_EVENT_FLAG_MASK_ALTERNATE;
    }
    if mods.contains(&LogicalKey::Command) {
        flags |= K_CG_EVENT_FLAG_MASK_COMMAND;
    }
    if mods.contains(&LogicalKey::CapsLock) {
        flags |= K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT;
    }
    flags
}

fn run_tap_thread(handler: CaptureCallback, ready_tx: mpsc::SyncSender<Result<usize, InputError>>) {
    let ctx = Box::new(TapContext {
        handler,
        last_flags: AtomicU64::new(0),
        tap_ptr: Mutex::new(None),
    });
    let ctx_raw = Box::into_raw(ctx);

    let mask: u64 = (1 << K_CG_EVENT_LEFT_MOUSE_DOWN)
        | (1 << K_CG_EVENT_LEFT_MOUSE_UP)
        | (1 << K_CG_EVENT_RIGHT_MOUSE_DOWN)
        | (1 << K_CG_EVENT_RIGHT_MOUSE_UP)
        | (1 << K_CG_EVENT_MOUSE_MOVED)
        | (1 << K_CG_EVENT_LEFT_MOUSE_DRAGGED)
        | (1 << K_CG_EVENT_RIGHT_MOUSE_DRAGGED)
        | (1 << K_CG_EVENT_KEY_DOWN)
        | (1 << K_CG_EVENT_KEY_UP)
        | (1 << K_CG_EVENT_FLAGS_CHANGED)
        | (1 << K_CG_EVENT_SCROLL_WHEEL)
        | (1 << K_CG_EVENT_OTHER_MOUSE_DOWN)
        | (1 << K_CG_EVENT_OTHER_MOUSE_UP)
        | (1 << K_CG_EVENT_OTHER_MOUSE_DRAGGED);

    // SAFETY: `ctx_raw` 指向堆上稳定的 `TapContext`，在当前线程结束 `CFRunLoopRun` 并移除 Source 后才释放。
    unsafe {
        let tap = CGEventTapCreate(
            K_CG_SESSION_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_DEFAULT,
            mask,
            event_tap_callback,
            ctx_raw.cast(),
        );
        if tap.is_null() {
            drop(Box::from_raw(ctx_raw));
            let _ = ready_tx.send(Err(InputError::Platform(
                "创建 CGEventTap 失败（请检查辅助功能或输入监控权限）".to_owned(),
            )));
            return;
        }
        *(*ctx_raw)
            .tap_ptr
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tap as usize);

        let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0);
        if source.is_null() {
            CFRelease(tap);
            drop(Box::from_raw(ctx_raw));
            let _ = ready_tx.send(Err(InputError::Platform(
                "创建 CFRunLoopSource 失败".to_owned(),
            )));
            return;
        }

        let loop_ref = CFRunLoopGetCurrent();
        CFRunLoopAddSource(loop_ref, source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);

        let _ = ready_tx.send(Ok(loop_ref as usize));

        CFRunLoopRun();

        CGEventTapEnable(tap, false);
        CFRunLoopRemoveSource(loop_ref, source, kCFRunLoopCommonModes);
        CFRelease(source);
        CFRelease(tap);
        drop(Box::from_raw(ctx_raw));
    }
}

/// CoreGraphics 事件钩子回调。
///
/// # Safety
/// 由 macOS `CFRunLoop` 在持有有效 `event` 与 `user_info`（即 `Box<TapContext>` 裸指针）时同步调用。
unsafe extern "C" fn event_tap_callback(
    _proxy: CGEventTapProxy,
    ev_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if user_info.is_null() {
        return event;
    }
    // SAFETY: `user_info` 生命周期覆盖整个 `CFRunLoopRun`，且当前仅在该线程内读取。
    let ctx = unsafe { &*(user_info.cast::<TapContext>()) };

    if ev_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || ev_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        if let Some(ptr) = *ctx
            .tap_ptr
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            // SAFETY: 系统因超时暂停 Tap 时重新启用。
            unsafe {
                CGEventTapEnable(ptr as CFMachPortRef, true);
            }
        }
        return event;
    }

    if event.is_null() {
        return event;
    }

    // 跳过本应用自己注入的事件，防止回环。
    // SAFETY: `event` 非空且由 CoreGraphics 传入。
    let user_data = unsafe { CGEventGetIntegerValueField(event, K_CG_EVENT_SOURCE_USER_DATA) };
    if user_data == INJECT_USER_DATA_MAGIC {
        return event;
    }

    // SAFETY: `event` 非空，读取事件坐标。
    let loc = unsafe { CGEventGetLocation(event) };

    if ev_type == K_CG_EVENT_FLAGS_CHANGED {
        // SAFETY: `event` 非空，读取当前修饰键标志位。
        let next_flags = unsafe { CGEventGetFlags(event) };
        let prev_flags = ctx.last_flags.swap(next_flags, Ordering::SeqCst);
        let mut suppress = false;
        for (mask, key) in [
            (K_CG_EVENT_FLAG_MASK_SHIFT, LogicalKey::Shift),
            (K_CG_EVENT_FLAG_MASK_CONTROL, LogicalKey::Control),
            (K_CG_EVENT_FLAG_MASK_ALTERNATE, LogicalKey::Option),
            (K_CG_EVENT_FLAG_MASK_COMMAND, LogicalKey::Command),
            (K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT, LogicalKey::CapsLock),
        ] {
            let was = (prev_flags & mask) != 0;
            let now = (next_flags & mask) != 0;
            if was != now
                && (ctx.handler)(
                    InputKind::Key {
                        code: key,
                        down: now,
                    },
                    loc.x,
                    loc.y,
                )
            {
                suppress = true;
            }
        }
        return if suppress { null_mut() } else { event };
    }

    let Some(kind) = translate_cg_event(ev_type, event) else {
        return event;
    };

    if (ctx.handler)(kind, loc.x, loc.y) {
        null_mut()
    } else {
        event
    }
}

fn translate_cg_event(ev_type: u32, event: CGEventRef) -> Option<InputKind> {
    // SAFETY: 调用前已校验 `event` 非空且处于回调生命周期内。
    unsafe {
        match ev_type {
            K_CG_EVENT_MOUSE_MOVED
            | K_CG_EVENT_LEFT_MOUSE_DRAGGED
            | K_CG_EVENT_RIGHT_MOUSE_DRAGGED
            | K_CG_EVENT_OTHER_MOUSE_DRAGGED => Some(InputKind::MoveRel {
                dx: CGEventGetDoubleValueField(event, K_CG_MOUSE_EVENT_DELTA_X),
                dy: CGEventGetDoubleValueField(event, K_CG_MOUSE_EVENT_DELTA_Y),
            }),
            K_CG_EVENT_LEFT_MOUSE_DOWN => Some(InputKind::Button {
                button: MouseButton::Left,
                down: true,
            }),
            K_CG_EVENT_LEFT_MOUSE_UP => Some(InputKind::Button {
                button: MouseButton::Left,
                down: false,
            }),
            K_CG_EVENT_RIGHT_MOUSE_DOWN => Some(InputKind::Button {
                button: MouseButton::Right,
                down: true,
            }),
            K_CG_EVENT_RIGHT_MOUSE_UP => Some(InputKind::Button {
                button: MouseButton::Right,
                down: false,
            }),
            K_CG_EVENT_OTHER_MOUSE_DOWN => Some(InputKind::Button {
                button: MouseButton::Middle,
                down: true,
            }),
            K_CG_EVENT_OTHER_MOUSE_UP => Some(InputKind::Button {
                button: MouseButton::Middle,
                down: false,
            }),
            K_CG_EVENT_SCROLL_WHEEL => Some(InputKind::Wheel {
                dx: CGEventGetIntegerValueField(event, K_CG_SCROLL_WHEEL_EVENT_DELTA_AXIS_2) as f64,
                dy: CGEventGetIntegerValueField(event, K_CG_SCROLL_WHEEL_EVENT_DELTA_AXIS_1) as f64,
            }),
            K_CG_EVENT_KEY_DOWN | K_CG_EVENT_KEY_UP => {
                let code = CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) as u16;
                let logic = from_macos_keycode(code)?;
                Some(InputKind::Key {
                    code: logic,
                    down: ev_type == K_CG_EVENT_KEY_DOWN,
                })
            }
            _ => None,
        }
    }
}

/// 查询当前进程是否已获得 macOS「辅助功能」授权。
pub(crate) fn is_accessibility_trusted() -> bool {
    // SAFETY: `AXIsProcessTrusted` 是无参数、线程安全的系统框架查询函数。
    unsafe { AXIsProcessTrusted() }
}

/// 弹出 macOS「辅助功能」系统授权提示并打开对应设置面板。
pub(crate) fn prompt_permission() {
    if is_accessibility_trusted() {
        return;
    }
    // SAFETY: 传入静态 CoreFoundation key/boolean 构造单元素选项字典并立即释放。
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let vals = [kCFBooleanTrue];
        let opts = CFDictionaryCreate(
            kCFAllocatorDefault,
            keys.as_ptr(),
            vals.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let _ = AXIsProcessTrustedWithOptions(opts);
        if !opts.is_null() {
            CFRelease(opts);
        }
    }
    let _ = Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

/// 返回 macOS 平台能力态势（R2 已就绪）。
pub(crate) fn platform_status() -> PlatformStatus {
    PlatformStatus {
        os: "macOS".to_owned(),
        supported: true,
        input_ready: true,
        drag_drop_ready: false,
        message: "macOS 键鼠捕获与多跳 Focus 已就绪；请授予「辅助功能」权限后在布局页启用。"
            .to_owned(),
    }
}

/// 检测辅助功能权限；未授权时返回中文引导提示。
pub(crate) fn check_permission() -> String {
    if is_accessibility_trusted() {
        String::new()
    } else {
        "尚未授予「辅助功能」权限：请在「系统设置 → 隐私与安全性 → 辅助功能」中勾选本应用（开发模式请添加 sharescreen 可执行文件）并重启；若仍无法捕获，请同时检查「输入监控」。"
            .to_owned()
    }
}
