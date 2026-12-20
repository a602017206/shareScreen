//go:build darwin

package darwin

/*
#cgo LDFLAGS: -framework CoreGraphics -framework ApplicationServices -framework Cocoa
#include <ApplicationServices/ApplicationServices.h>
#include <CoreGraphics/CoreGraphics.h>
#include <stdint.h>

extern CGEventRef goShareScreenEventCallback(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *refcon);

static CGEventRef cShareScreenCallback(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *refcon) {
	return goShareScreenEventCallback(proxy, type, event, refcon);
}

static CFMachPortRef createTap(void *refcon) {
	CGEventMask mask = CGEventMaskBit(kCGEventMouseMoved) |
		CGEventMaskBit(kCGEventLeftMouseDragged) |
		CGEventMaskBit(kCGEventRightMouseDragged) |
		CGEventMaskBit(kCGEventOtherMouseDragged) |
		CGEventMaskBit(kCGEventLeftMouseDown) |
		CGEventMaskBit(kCGEventLeftMouseUp) |
		CGEventMaskBit(kCGEventRightMouseDown) |
		CGEventMaskBit(kCGEventRightMouseUp) |
		CGEventMaskBit(kCGEventOtherMouseDown) |
		CGEventMaskBit(kCGEventOtherMouseUp) |
		CGEventMaskBit(kCGEventScrollWheel) |
		CGEventMaskBit(kCGEventKeyDown) |
		CGEventMaskBit(kCGEventKeyUp) |
		CGEventMaskBit(kCGEventFlagsChanged);
	return CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault, mask, cShareScreenCallback, refcon);
}

static void enableTap(CFMachPortRef tap) {
	CGEventTapEnable(tap, true);
}

static int axTrusted(void) {
	return AXIsProcessTrusted() ? 1 : 0;
}

// 弹出系统「辅助功能」授权提示（若尚未授权）。
static int axTrustedPrompt(void) {
	const void *keys[] = { kAXTrustedCheckOptionPrompt };
	const void *vals[] = { kCFBooleanTrue };
	CFDictionaryRef opts = CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 1,
		&kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
	int ok = AXIsProcessTrustedWithOptions(opts) ? 1 : 0;
	if (opts) CFRelease(opts);
	return ok;
}

static CGEventRef createScroll(int32_t dy, int32_t dx) {
	return CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitLine, 2, dy, dx);
}

static CGEventRef createKey(CGKeyCode code, int down) {
	return CGEventCreateKeyboardEvent(NULL, code, down ? true : false);
}

static void warpCursor(double x, double y) {
	CGWarpMouseCursorPosition(CGPointMake(x, y));
	CGAssociateMouseAndMouseCursorPosition(true);
}
*/
import "C"
import (
	"fmt"
	"os/exec"
	"runtime"
	"sync"
	"unsafe"

	"shareScreen/internal/input/keymap"
	"shareScreen/internal/protocol"
)

type Platform struct {
	mu      sync.Mutex
	tap     C.CFMachPortRef
	source  C.CFRunLoopSourceRef
	loop    C.CFRunLoopRef
	running bool
	done    chan struct{}
	handler func(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool)
}

var global *Platform

// New 创建 macOS 平台适配。
func New() *Platform {
	p := &Platform{}
	global = p
	return p
}

func (p *Platform) Name() string { return "macOS" }

func (p *Platform) CheckPermission() string {
	if C.axTrusted() == 1 {
		return ""
	}
	return "需要辅助功能权限才能捕获键鼠。开发模式（wails dev）没有 .app：请在「系统设置 → 隐私与安全性 → 辅助功能」点「+」，添加 build/bin/shareScreen（或活动监视器里同名进程），改完后完全退出再开。若仍失败，同页再开「输入监控」。"
}

// PromptPermission 触发系统授权对话框（无则打开设置页）。
func (p *Platform) PromptPermission() {
	if C.axTrusted() == 1 {
		return
	}
	_ = C.axTrustedPrompt()
	_ = exec.Command("open", "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").Start()
}

func (p *Platform) ScreenSize() (float64, float64) {
	id := C.CGMainDisplayID()
	w := float64(C.CGDisplayPixelsWide(id))
	h := float64(C.CGDisplayPixelsHigh(id))
	if w <= 0 {
		w = 1920
	}
	if h <= 0 {
		h = 1080
	}
	return w, h
}

func (p *Platform) Start(handler func(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool)) error {
	p.mu.Lock()
	if p.running {
		p.mu.Unlock()
		return nil
	}
	if C.axTrusted() == 0 {
		p.mu.Unlock()
		return fmt.Errorf(p.CheckPermission())
	}
	p.handler = handler
	global = p
	p.done = make(chan struct{})
	ready := make(chan error, 1)
	p.mu.Unlock()

	// 专用 OS 线程跑 CFRunLoop：startup 常在非主线程，挂到 main run loop 不可靠。
	go p.runTapLoop(ready)
	return <-ready
}

func (p *Platform) runTapLoop(ready chan<- error) {
	runtime.LockOSThread()
	defer func() {
		p.mu.Lock()
		done := p.done
		p.cleanupTapLocked()
		p.mu.Unlock()
		if done != nil {
			close(done)
		}
	}()

	// 不可把含 Go 指针的 Platform 传入 C；回调改用 global。
	tap := C.createTap(nil)
	if tap == 0 {
		ready <- fmt.Errorf("创建事件钩子失败（请检查辅助功能/输入监控权限）")
		return
	}
	src := C.CFMachPortCreateRunLoopSource(C.kCFAllocatorDefault, tap, 0)
	if src == 0 {
		C.CFRelease(C.CFTypeRef(tap))
		ready <- fmt.Errorf("创建 RunLoop 源失败")
		return
	}
	loop := C.CFRunLoopGetCurrent()
	C.CFRunLoopAddSource(loop, src, C.kCFRunLoopCommonModes)
	C.enableTap(tap)

	p.mu.Lock()
	p.tap = tap
	p.source = src
	p.loop = loop
	p.running = true
	p.mu.Unlock()
	ready <- nil

	C.CFRunLoopRun()
}

func (p *Platform) Stop() error {
	p.mu.Lock()
	if !p.running {
		p.mu.Unlock()
		return nil
	}
	loop := p.loop
	done := p.done
	p.handler = nil
	p.mu.Unlock()
	if loop != 0 {
		C.CFRunLoopStop(loop)
	}
	if done != nil {
		<-done
	}
	return nil
}

func (p *Platform) cleanupTapLocked() {
	if p.tap != 0 {
		C.CGEventTapEnable(p.tap, false)
	}
	if p.source != 0 && p.loop != 0 {
		C.CFRunLoopRemoveSource(p.loop, p.source, C.kCFRunLoopCommonModes)
		C.CFRelease(C.CFTypeRef(p.source))
		p.source = 0
	}
	if p.tap != 0 {
		C.CFRelease(C.CFTypeRef(p.tap))
		p.tap = 0
	}
	p.loop = 0
	p.running = false
	p.done = nil
}

// WarpCursor 将系统光标移到指定像素位置。
func (p *Platform) WarpCursor(x, y float64) error {
	C.warpCursor(C.double(x), C.double(y))
	return nil
}

//export goShareScreenEventCallback
func goShareScreenEventCallback(proxy C.CGEventTapProxy, typ C.CGEventType, event C.CGEventRef, refcon unsafe.Pointer) C.CGEventRef {
	p := global
	if p == nil || p.handler == nil {
		return event
	}
	loc := C.CGEventGetLocation(event)
	cx := float64(loc.x)
	cy := float64(loc.y)
	ev, ok := translateEvent(typ, event)
	if !ok {
		return event
	}
	suppress := false
	p.handler(ev, cx, cy, &suppress)
	if suppress {
		return 0
	}
	return event
}

func translateEvent(typ C.CGEventType, event C.CGEventRef) (protocol.InputEvent, bool) {
	switch typ {
	case C.kCGEventMouseMoved, C.kCGEventLeftMouseDragged, C.kCGEventRightMouseDragged, C.kCGEventOtherMouseDragged:
		dx := C.CGEventGetDoubleValueField(event, C.kCGMouseEventDeltaX)
		dy := C.CGEventGetDoubleValueField(event, C.kCGMouseEventDeltaY)
		return protocol.InputEvent{Kind: protocol.InputMoveRel, DX: float64(dx), DY: float64(dy)}, true
	case C.kCGEventLeftMouseDown:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 1, Down: true}, true
	case C.kCGEventLeftMouseUp:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 1, Down: false}, true
	case C.kCGEventRightMouseDown:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 2, Down: true}, true
	case C.kCGEventRightMouseUp:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 2, Down: false}, true
	case C.kCGEventOtherMouseDown:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 3, Down: true}, true
	case C.kCGEventOtherMouseUp:
		return protocol.InputEvent{Kind: protocol.InputButton, Button: 3, Down: false}, true
	case C.kCGEventScrollWheel:
		dy := C.CGEventGetIntegerValueField(event, C.kCGScrollWheelEventDeltaAxis1)
		dx := C.CGEventGetIntegerValueField(event, C.kCGScrollWheelEventDeltaAxis2)
		return protocol.InputEvent{Kind: protocol.InputWheel, WheelX: float64(dx), WheelY: float64(dy)}, true
	case C.kCGEventKeyDown, C.kCGEventKeyUp:
		code := int(C.CGEventGetIntegerValueField(event, C.kCGKeyboardEventKeycode))
		logic, ok := fromMacKey(code)
		if !ok {
			return protocol.InputEvent{}, false
		}
		return protocol.InputEvent{Kind: protocol.InputKey, KeyCode: logic, Down: typ == C.kCGEventKeyDown}, true
	default:
		return protocol.InputEvent{}, false
	}
}

func (p *Platform) Inject(ev protocol.InputEvent) error {
	switch ev.Kind {
	case protocol.InputMoveRel:
		loc := C.CGEventGetLocation(0)
		// get current by creating null event
		evRef := C.CGEventCreate(0)
		if evRef != 0 {
			loc = C.CGEventGetLocation(evRef)
			C.CFRelease(C.CFTypeRef(evRef))
		}
		nx := loc.x + C.CGFloat(ev.DX)
		ny := loc.y + C.CGFloat(ev.DY)
		move := C.CGEventCreateMouseEvent(0, C.kCGEventMouseMoved, C.CGPointMake(nx, ny), C.kCGMouseButtonLeft)
		if move == 0 {
			return fmt.Errorf("创建鼠标事件失败")
		}
		C.CGEventPost(C.kCGHIDEventTap, move)
		C.CFRelease(C.CFTypeRef(move))
	case protocol.InputMoveAbs:
		w, h := p.ScreenSize()
		x, y := ev.X, ev.Y
		if ev.AbsNorm {
			x *= w
			y *= h
		}
		move := C.CGEventCreateMouseEvent(0, C.kCGEventMouseMoved, C.CGPointMake(C.CGFloat(x), C.CGFloat(y)), C.kCGMouseButtonLeft)
		if move == 0 {
			return fmt.Errorf("创建鼠标事件失败")
		}
		C.CGEventPost(C.kCGHIDEventTap, move)
		C.CFRelease(C.CFTypeRef(move))
	case protocol.InputButton:
		locEv := C.CGEventCreate(0)
		loc := C.CGPointMake(0, 0)
		if locEv != 0 {
			loc = C.CGEventGetLocation(locEv)
			C.CFRelease(C.CFTypeRef(locEv))
		}
		var etype C.CGEventType
		var button C.CGMouseButton
		switch ev.Button {
		case 2:
			button = C.kCGMouseButtonRight
			if ev.Down {
				etype = C.kCGEventRightMouseDown
			} else {
				etype = C.kCGEventRightMouseUp
			}
		case 3:
			button = C.kCGMouseButtonCenter
			if ev.Down {
				etype = C.kCGEventOtherMouseDown
			} else {
				etype = C.kCGEventOtherMouseUp
			}
		default:
			button = C.kCGMouseButtonLeft
			if ev.Down {
				etype = C.kCGEventLeftMouseDown
			} else {
				etype = C.kCGEventLeftMouseUp
			}
		}
		me := C.CGEventCreateMouseEvent(0, etype, loc, button)
		if me == 0 {
			return fmt.Errorf("创建按键事件失败")
		}
		C.CGEventPost(C.kCGHIDEventTap, me)
		C.CFRelease(C.CFTypeRef(me))
	case protocol.InputWheel:
		we := C.createScroll(C.int32_t(ev.WheelY), C.int32_t(ev.WheelX))
		if we == 0 {
			return fmt.Errorf("创建滚轮事件失败")
		}
		C.CGEventPost(C.kCGHIDEventTap, we)
		C.CFRelease(C.CFTypeRef(we))
	case protocol.InputKey:
		mac, ok := toMacKey(ev.KeyCode)
		if !ok {
			return nil
		}
		down := 0
		if ev.Down {
			down = 1
		}
		ke := C.createKey(C.CGKeyCode(mac), C.int(down))
		if ke == 0 {
			return fmt.Errorf("创建键盘事件失败")
		}
		C.CGEventPost(C.kCGHIDEventTap, ke)
		C.CFRelease(C.CFTypeRef(ke))
	case protocol.InputFocusEnter:
		return p.Inject(protocol.InputEvent{Kind: protocol.InputMoveAbs, X: ev.X, Y: ev.Y, AbsNorm: ev.AbsNorm})
	case protocol.InputFocusLeave:
		return nil
	}
	return nil
}

func fromMacKey(code int) (int, bool) {
	if v, ok := macToLogic[code]; ok {
		return v, true
	}
	return 0, false
}

func toMacKey(logic int) (int, bool) {
	if v, ok := logicToMac[logic]; ok {
		return v, true
	}
	return 0, false
}

// mac keycodes (ANSI)
var macToLogic = map[int]int{
	0: keymap.KeyA, 11: keymap.KeyB, 8: keymap.KeyC, 2: keymap.KeyD, 14: keymap.KeyE,
	3: keymap.KeyF, 5: keymap.KeyG, 4: keymap.KeyH, 34: keymap.KeyI, 38: keymap.KeyJ,
	40: keymap.KeyK, 37: keymap.KeyL, 46: keymap.KeyM, 45: keymap.KeyN, 31: keymap.KeyO,
	35: keymap.KeyP, 12: keymap.KeyQ, 15: keymap.KeyR, 1: keymap.KeyS, 17: keymap.KeyT,
	32: keymap.KeyU, 9: keymap.KeyV, 13: keymap.KeyW, 7: keymap.KeyX, 16: keymap.KeyY,
	6: keymap.KeyZ,
	29: keymap.Key0, 18: keymap.Key1, 19: keymap.Key2, 20: keymap.Key3, 21: keymap.Key4,
	23: keymap.Key5, 22: keymap.Key6, 26: keymap.Key7, 28: keymap.Key8, 25: keymap.Key9,
	49: keymap.KeySpace, 36: keymap.KeyReturn, 48: keymap.KeyTab, 53: keymap.KeyEscape,
	51: keymap.KeyBackspace, 117: keymap.KeyDelete,
	123: keymap.KeyLeft, 124: keymap.KeyRight, 126: keymap.KeyUp, 125: keymap.KeyDown,
	56: keymap.KeyShift, 60: keymap.KeyShift, 59: keymap.KeyControl, 62: keymap.KeyControl,
	58: keymap.KeyOption, 61: keymap.KeyOption, 55: keymap.KeyCommand, 54: keymap.KeyCommand,
	122: keymap.KeyF1, 120: keymap.KeyF2, 99: keymap.KeyF3, 118: keymap.KeyF4,
	96: keymap.KeyF5, 97: keymap.KeyF6, 98: keymap.KeyF7, 100: keymap.KeyF8,
	101: keymap.KeyF9, 109: keymap.KeyF10, 103: keymap.KeyF11, 111: keymap.KeyF12,
}

var logicToMac map[int]int

func init() {
	logicToMac = map[int]int{}
	for m, l := range macToLogic {
		if _, ok := logicToMac[l]; !ok {
			logicToMac[l] = m
		}
	}
}
