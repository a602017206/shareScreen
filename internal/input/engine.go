package input

import (
	"sync"

	"shareScreen/internal/focus"
	"shareScreen/internal/input/keymap"
	"shareScreen/internal/protocol"
)

// Sender 将输入发往指定设备。
type Sender func(deviceID string, ev protocol.InputEvent) error

// Engine 协调捕获、焦点与转发。
type Engine struct {
	mu sync.Mutex

	selfID       string
	platform     Platform
	focus        *focus.Machine
	send         Sender
	isController func() bool
	epoch        func() uint64

	running bool
	wanted  bool // 用户是否请求启用捕获
}

// NewEngine 创建输入引擎。
func NewEngine(selfID string, plat Platform, fm *focus.Machine, send Sender, isController func() bool, epoch func() uint64) *Engine {
	return &Engine{
		selfID:       selfID,
		platform:     plat,
		focus:        fm,
		send:         send,
		isController: isController,
		epoch:        epoch,
	}
}

// StartCapture 仅当本机为 Controller 时启用捕获。
func (e *Engine) StartCapture() error {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.wanted = true
	return e.startLocked()
}

func (e *Engine) startLocked() error {
	if e.running {
		return nil
	}
	if e.isController != nil && !e.isController() {
		return nil
	}
	w, h := e.platform.ScreenSize()
	e.focus.SetScreen(focus.Screen{Width: w, Height: h})
	err := e.platform.Start(e.onLocal)
	if err != nil {
		return err
	}
	e.running = true
	return nil
}

// StopCapture 停止捕获。
func (e *Engine) StopCapture() {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.wanted = false
	e.stopLocked()
}

func (e *Engine) stopLocked() {
	if !e.running {
		return
	}
	_ = e.platform.Stop()
	e.running = false
}

// SyncControllerRole 根据是否主控启停捕获（不会在用户未启用时自动开捕获）。
func (e *Engine) SyncControllerRole() {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.isController != nil && e.isController() {
		if e.wanted {
			_ = e.startLocked()
		}
		return
	}
	e.stopLocked()
	_, _ = e.focus.ReturnHome()
}

func (e *Engine) onLocal(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool) {
	if e.isController != nil && !e.isController() {
		*suppress = false
		return
	}
	res := e.focus.HandleLocal(ev, cursorX, cursorY)
	*suppress = res.Suppress

	ep := uint64(0)
	if e.epoch != nil {
		ep = e.epoch()
	}

	if res.Home && res.Target != "" {
		for _, k := range e.focus.ModifierKeys() {
			_ = e.send(res.Target, protocol.InputEvent{Kind: protocol.InputKey, KeyCode: k, Down: false, Epoch: ep})
		}
		e.focus.ClearModifiers()
		_ = e.send(res.Target, protocol.InputEvent{Kind: protocol.InputFocusLeave, Epoch: ep})
		_ = e.platform.WarpCursor(res.HomeX, res.HomeY)
		return
	}
	if res.Enter != nil && res.Target != "" {
		e.focus.ClearModifiers()
		enter := *res.Enter
		enter.Epoch = ep
		_ = e.send(res.Target, enter)
		return
	}
	if res.Forward != nil && res.Target != "" {
		fwd := *res.Forward
		fwd.Epoch = ep
		_ = e.send(res.Target, fwd)
	}
}

// HandleRemote 处理对端发来的输入（本机为 Focus 时注入）。
func (e *Engine) HandleRemote(fromID string, ev protocol.InputEvent) {
	if e.epoch != nil && ev.Epoch != 0 && ev.Epoch < e.epoch() {
		return
	}
	// FocusLeave：弹起修饰键
	if ev.Kind == protocol.InputFocusLeave {
		for _, k := range []int{keymap.KeyShift, keymap.KeyControl, keymap.KeyOption, keymap.KeyCommand} {
			_ = e.platform.Inject(protocol.InputEvent{Kind: protocol.InputKey, KeyCode: k, Down: false})
		}
		return
	}
	_ = e.platform.Inject(ev)
}

// PermissionMessage 权限提示。
func (e *Engine) PermissionMessage() string {
	return e.platform.CheckPermission()
}

// PromptPermission 弹出系统授权引导（平台可选实现）。
func (e *Engine) PromptPermission() {
	type prompter interface{ PromptPermission() }
	if p, ok := e.platform.(prompter); ok {
		p.PromptPermission()
	}
}

// PlatformName 平台名。
func (e *Engine) PlatformName() string {
	return e.platform.Name()
}
