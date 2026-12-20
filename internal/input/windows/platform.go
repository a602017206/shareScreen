//go:build windows

package windows

import (
	"fmt"
	"runtime"
	"sync"
	"syscall"
	"unsafe"

	"shareScreen/internal/input/keymap"
	"shareScreen/internal/protocol"

	"golang.org/x/sys/windows"
)

var (
	user32                  = windows.NewLazySystemDLL("user32.dll")
	kernel32                = windows.NewLazySystemDLL("kernel32.dll")
	procSetWindowsHookExW   = user32.NewProc("SetWindowsHookExW")
	procUnhookWindowsHookEx = user32.NewProc("UnhookWindowsHookEx")
	procCallNextHookEx      = user32.NewProc("CallNextHookEx")
	procGetMessageW         = user32.NewProc("GetMessageW")
	procTranslateMessage    = user32.NewProc("TranslateMessage")
	procDispatchMessageW    = user32.NewProc("DispatchMessageW")
	procPostThreadMessageW  = user32.NewProc("PostThreadMessageW")
	procGetCursorPos        = user32.NewProc("GetCursorPos")
	procSetCursorPos        = user32.NewProc("SetCursorPos")
	procSendInput           = user32.NewProc("SendInput")
	procGetSystemMetrics    = user32.NewProc("GetSystemMetrics")
	procGetCurrentThreadId  = kernel32.NewProc("GetCurrentThreadId")
)

const (
	whMouseLL    = 14
	whKeyboardLL = 13
	wmQuit       = 0x0012
	smCXScreen   = 0
	smCYScreen   = 1

	inputMouse    = 0
	inputKeyboard = 1

	mouseMove       = 0x0001
	mouseLeftDown   = 0x0002
	mouseLeftUp     = 0x0004
	mouseRightDown  = 0x0008
	mouseRightUp    = 0x0010
	mouseMiddleDown = 0x0020
	mouseMiddleUp   = 0x0040
	mouseWheel      = 0x0800
	mouseHWheel     = 0x1000
	mouseMoveAbs    = 0x8000
	mouseVirtualDesk = 0x4000

	keyEventKeyUp  = 0x0002
	llkhfInjected  = 0x00000010
	llmhfInjected  = 0x00000001

	// sizeof(INPUT) on Windows x64
	inputSize = 40
)

type point struct {
	X, Y int32
}

type msg struct {
	Hwnd    uintptr
	Message uint32
	WParam  uintptr
	LParam  uintptr
	Time    uint32
	Pt      point
}

type msllhook struct {
	Pt        point
	MouseData uint32
	Flags     uint32
	Time      uint32
	ExtraInfo uintptr
}

type kbdllhook struct {
	VKCode    uint32
	ScanCode  uint32
	Flags     uint32
	Time      uint32
	ExtraInfo uintptr
}

// winInput 对应 Windows INPUT（x64：type + pad + 32 字节 union）。
type winInput struct {
	Type uint32
	_    uint32
	Data [32]byte
}

// Platform Windows 键鼠适配（LL Hook 捕获 + SendInput 注入）。
type Platform struct {
	mu       sync.Mutex
	running  bool
	threadID uint32
	done     chan struct{}
	handler  func(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool)

	mouseHook uintptr
	keyHook   uintptr
	lastX     int32
	lastY     int32
}

var global *Platform

// New 创建 Windows 平台适配。
func New() *Platform {
	p := &Platform{}
	global = p
	return p
}

func (p *Platform) Name() string { return "Windows" }

func (p *Platform) CheckPermission() string {
	return ""
}

func (p *Platform) ScreenSize() (float64, float64) {
	w, _, _ := procGetSystemMetrics.Call(uintptr(smCXScreen))
	h, _, _ := procGetSystemMetrics.Call(uintptr(smCYScreen))
	if w == 0 {
		w = 1920
	}
	if h == 0 {
		h = 1080
	}
	return float64(w), float64(h)
}

func (p *Platform) Start(handler func(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool)) error {
	p.mu.Lock()
	if p.running {
		p.mu.Unlock()
		return nil
	}
	p.handler = handler
	global = p
	p.done = make(chan struct{})
	ready := make(chan error, 1)
	p.mu.Unlock()

	go p.hookLoop(ready)
	return <-ready
}

func (p *Platform) hookLoop(ready chan<- error) {
	runtime.LockOSThread()
	defer func() {
		p.mu.Lock()
		done := p.done
		p.unhookLocked()
		p.running = false
		p.threadID = 0
		p.done = nil
		p.mu.Unlock()
		if done != nil {
			close(done)
		}
	}()

	tid, _, _ := procGetCurrentThreadId.Call()
	mouseCB := syscall.NewCallback(mouseHookProc)
	keyCB := syscall.NewCallback(keyboardHookProc)

	mh, _, err := procSetWindowsHookExW.Call(uintptr(whMouseLL), mouseCB, 0, 0)
	if mh == 0 {
		ready <- fmt.Errorf("安装鼠标钩子失败: %v", err)
		return
	}
	kh, _, err := procSetWindowsHookExW.Call(uintptr(whKeyboardLL), keyCB, 0, 0)
	if kh == 0 {
		procUnhookWindowsHookEx.Call(mh)
		ready <- fmt.Errorf("安装键盘钩子失败: %v", err)
		return
	}

	var pt point
	procGetCursorPos.Call(uintptr(unsafe.Pointer(&pt)))

	p.mu.Lock()
	p.mouseHook = mh
	p.keyHook = kh
	p.threadID = uint32(tid)
	p.lastX, p.lastY = pt.X, pt.Y
	p.running = true
	p.mu.Unlock()
	ready <- nil

	var m msg
	for {
		ret, _, _ := procGetMessageW.Call(uintptr(unsafe.Pointer(&m)), 0, 0, 0)
		if int32(ret) <= 0 {
			break
		}
		procTranslateMessage.Call(uintptr(unsafe.Pointer(&m)))
		procDispatchMessageW.Call(uintptr(unsafe.Pointer(&m)))
	}
}

func (p *Platform) Stop() error {
	p.mu.Lock()
	if !p.running {
		p.mu.Unlock()
		return nil
	}
	tid := p.threadID
	done := p.done
	p.handler = nil
	p.mu.Unlock()
	if tid != 0 {
		procPostThreadMessageW.Call(uintptr(tid), uintptr(wmQuit), 0, 0)
	}
	if done != nil {
		<-done
	}
	return nil
}

func (p *Platform) unhookLocked() {
	if p.mouseHook != 0 {
		procUnhookWindowsHookEx.Call(p.mouseHook)
		p.mouseHook = 0
	}
	if p.keyHook != 0 {
		procUnhookWindowsHookEx.Call(p.keyHook)
		p.keyHook = 0
	}
}

func (p *Platform) WarpCursor(x, y float64) error {
	r, _, err := procSetCursorPos.Call(uintptr(int32(x)), uintptr(int32(y)))
	if r == 0 {
		return fmt.Errorf("SetCursorPos: %v", err)
	}
	p.mu.Lock()
	p.lastX, p.lastY = int32(x), int32(y)
	p.mu.Unlock()
	return nil
}

func mouseHookProc(nCode int, wParam uintptr, lParam uintptr) uintptr {
	p := global
	if p == nil || nCode < 0 {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}
	info := (*msllhook)(unsafe.Pointer(lParam))
	if info.Flags&llmhfInjected != 0 {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}

	const (
		wmMouseMove   = 0x0200
		wmLButtonDown = 0x0201
		wmLButtonUp   = 0x0202
		wmRButtonDown = 0x0204
		wmRButtonUp   = 0x0205
		wmMButtonDown = 0x0207
		wmMButtonUp   = 0x0208
		wmMouseWheel  = 0x020A
		wmMouseHWheel = 0x020E
	)

	var ev protocol.InputEvent
	ok := true
	switch wParam {
	case wmMouseMove:
		p.mu.Lock()
		dx := float64(info.Pt.X - p.lastX)
		dy := float64(info.Pt.Y - p.lastY)
		p.lastX, p.lastY = info.Pt.X, info.Pt.Y
		p.mu.Unlock()
		ev = protocol.InputEvent{Kind: protocol.InputMoveRel, DX: dx, DY: dy}
	case wmLButtonDown:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 1, Down: true}
	case wmLButtonUp:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 1, Down: false}
	case wmRButtonDown:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 2, Down: true}
	case wmRButtonUp:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 2, Down: false}
	case wmMButtonDown:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 3, Down: true}
	case wmMButtonUp:
		ev = protocol.InputEvent{Kind: protocol.InputButton, Button: 3, Down: false}
	case wmMouseWheel:
		delta := int16(info.MouseData >> 16)
		ev = protocol.InputEvent{Kind: protocol.InputWheel, WheelY: float64(delta / 120)}
	case wmMouseHWheel:
		delta := int16(info.MouseData >> 16)
		ev = protocol.InputEvent{Kind: protocol.InputWheel, WheelX: float64(delta / 120)}
	default:
		ok = false
	}
	if ok && p.handler != nil {
		suppress := false
		p.handler(ev, float64(info.Pt.X), float64(info.Pt.Y), &suppress)
		if suppress {
			return 1
		}
	}
	r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
	return r
}

func keyboardHookProc(nCode int, wParam uintptr, lParam uintptr) uintptr {
	p := global
	if p == nil || nCode < 0 {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}
	info := (*kbdllhook)(unsafe.Pointer(lParam))
	if info.Flags&llkhfInjected != 0 {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}
	const (
		wmKeyDown    = 0x0100
		wmKeyUp      = 0x0101
		wmSysKeyDown = 0x0104
		wmSysKeyUp   = 0x0105
	)
	down := wParam == wmKeyDown || wParam == wmSysKeyDown
	up := wParam == wmKeyUp || wParam == wmSysKeyUp
	if !down && !up {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}
	logic, ok := keymap.FromWinVK(int(info.VKCode))
	if !ok {
		r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
		return r
	}
	ev := protocol.InputEvent{Kind: protocol.InputKey, KeyCode: logic, Down: down}
	if p.handler != nil {
		var pt point
		procGetCursorPos.Call(uintptr(unsafe.Pointer(&pt)))
		suppress := false
		p.handler(ev, float64(pt.X), float64(pt.Y), &suppress)
		if suppress {
			return 1
		}
	}
	r, _, _ := procCallNextHookEx.Call(0, uintptr(nCode), wParam, lParam)
	return r
}

func (p *Platform) Inject(ev protocol.InputEvent) error {
	switch ev.Kind {
	case protocol.InputMoveRel:
		return sendMouse(int32(ev.DX), int32(ev.DY), 0, mouseMove)
	case protocol.InputMoveAbs:
		w, h := p.ScreenSize()
		x, y := ev.X, ev.Y
		if ev.AbsNorm {
			x *= w
			y *= h
		}
		ax := int32(x * 65535 / w)
		ay := int32(y * 65535 / h)
		return sendMouse(ax, ay, 0, mouseMove|mouseMoveAbs|mouseVirtualDesk)
	case protocol.InputButton:
		var flags uint32
		switch ev.Button {
		case 2:
			if ev.Down {
				flags = mouseRightDown
			} else {
				flags = mouseRightUp
			}
		case 3:
			if ev.Down {
				flags = mouseMiddleDown
			} else {
				flags = mouseMiddleUp
			}
		default:
			if ev.Down {
				flags = mouseLeftDown
			} else {
				flags = mouseLeftUp
			}
		}
		return sendMouse(0, 0, 0, flags)
	case protocol.InputWheel:
		if ev.WheelY != 0 {
			if err := sendMouse(0, 0, uint32(int32(ev.WheelY*120)), mouseWheel); err != nil {
				return err
			}
		}
		if ev.WheelX != 0 {
			return sendMouse(0, 0, uint32(int32(ev.WheelX*120)), mouseHWheel)
		}
		return nil
	case protocol.InputKey:
		vk, ok := keymap.ToWinVK(ev.KeyCode)
		if !ok {
			return nil
		}
		flags := uint32(0)
		if !ev.Down {
			flags = keyEventKeyUp
		}
		return sendKey(uint16(vk), flags)
	case protocol.InputFocusEnter:
		return p.Inject(protocol.InputEvent{Kind: protocol.InputMoveAbs, X: ev.X, Y: ev.Y, AbsNorm: ev.AbsNorm})
	case protocol.InputFocusLeave:
		return nil
	}
	return nil
}

func sendMouse(dx, dy int32, data, flags uint32) error {
	var in winInput
	in.Type = inputMouse
	*(*int32)(unsafe.Pointer(&in.Data[0])) = dx
	*(*int32)(unsafe.Pointer(&in.Data[4])) = dy
	*(*uint32)(unsafe.Pointer(&in.Data[8])) = data
	*(*uint32)(unsafe.Pointer(&in.Data[12])) = flags
	n, _, err := procSendInput.Call(1, uintptr(unsafe.Pointer(&in)), inputSize)
	if n != 1 {
		return fmt.Errorf("SendInput mouse: %v", err)
	}
	return nil
}

func sendKey(vk uint16, flags uint32) error {
	var in winInput
	in.Type = inputKeyboard
	*(*uint16)(unsafe.Pointer(&in.Data[0])) = vk
	*(*uint16)(unsafe.Pointer(&in.Data[2])) = 0
	*(*uint32)(unsafe.Pointer(&in.Data[4])) = flags
	n, _, err := procSendInput.Call(1, uintptr(unsafe.Pointer(&in)), inputSize)
	if n != 1 {
		return fmt.Errorf("SendInput key: %v", err)
	}
	return nil
}
