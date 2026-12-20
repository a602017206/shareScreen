package focus

import (
	"sync"

	"shareScreen/internal/layout"
	"shareScreen/internal/protocol"
)

// Screen 本机屏幕尺寸（像素）。
type Screen struct {
	Width  float64
	Height float64
}

// Machine 焦点状态机。
type Machine struct {
	mu sync.Mutex

	selfID string
	focus  string
	layout *layout.Graph
	screen Screen

	remoteX float64
	remoteY float64

	modsDown map[int]bool
}

// New 创建状态机，初始焦点在本机。
func New(selfID string, g *layout.Graph, screen Screen) *Machine {
	return &Machine{
		selfID:   selfID,
		focus:    selfID,
		layout:   g,
		screen:   screen,
		modsDown: map[int]bool{},
	}
}

// FocusID 当前焦点。
func (m *Machine) FocusID() string {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.focus
}

// SetScreen 更新屏幕尺寸。
func (m *Machine) SetScreen(s Screen) {
	m.mu.Lock()
	m.screen = s
	m.mu.Unlock()
}

// SetFocus 强制设置焦点。
func (m *Machine) SetFocus(id string) (leave *protocol.InputEvent, enter *protocol.InputEvent) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if id == m.focus {
		return nil, nil
	}
	leave = &protocol.InputEvent{Kind: protocol.InputFocusLeave}
	m.focus = id
	enter = &protocol.InputEvent{Kind: protocol.InputFocusEnter}
	return leave, enter
}

// ReturnHome 焦点回到本机。
func (m *Machine) ReturnHome() (leave *protocol.InputEvent, enter *protocol.InputEvent) {
	return m.SetFocus(m.selfID)
}

// Result 处理本地捕获事件后的决策。
type Result struct {
	Suppress bool
	Forward  *protocol.InputEvent
	Leave    *protocol.InputEvent
	Enter    *protocol.InputEvent
	Target   string
	Home     bool    // 焦点回到本机
	HomeX    float64 // 回家后本机光标像素坐标
	HomeY    float64
}

// HandleLocal 处理本机捕获到的事件（仅 Controller 调用）。
func (m *Machine) HandleLocal(ev protocol.InputEvent, cursorX, cursorY float64) Result {
	m.mu.Lock()
	defer m.mu.Unlock()

	if ev.Kind == protocol.InputKey {
		if ev.Down {
			m.modsDown[ev.KeyCode] = true
		} else {
			delete(m.modsDown, ev.KeyCode)
		}
	}

	if m.focus == m.selfID {
		if ev.Kind == protocol.InputMoveRel || ev.Kind == protocol.InputMoveAbs {
			side := edgeSide(cursorX, cursorY, m.screen)
			if side != "" {
				if n, ok := m.layout.Neighbor(m.selfID, side); ok {
					leave := &protocol.InputEvent{Kind: protocol.InputFocusLeave}
					m.focus = n
					m.remoteX, m.remoteY = enterPos(side, cursorX, cursorY, m.screen)
					enter := &protocol.InputEvent{
						Kind:    protocol.InputFocusEnter,
						AbsNorm: true,
						X:       m.remoteX / m.screen.Width,
						Y:       m.remoteY / m.screen.Height,
					}
					return Result{Suppress: true, Leave: leave, Enter: enter, Target: n}
				}
			}
		}
		return Result{Suppress: false}
	}

	// 焦点在远程：更新虚拟光标，可能穿越回本机
	if ev.Kind == protocol.InputMoveRel {
		m.remoteX += ev.DX
		m.remoteY += ev.DY
		m.remoteX = clamp(m.remoteX, 0, m.screen.Width-1)
		m.remoteY = clamp(m.remoteY, 0, m.screen.Height-1)
		side := edgeSide(m.remoteX, m.remoteY, m.screen)
		if side != "" {
			if n, ok := m.layout.Neighbor(m.focus, side); ok && n == m.selfID {
				old := m.focus
				leave := &protocol.InputEvent{Kind: protocol.InputFocusLeave}
				// 远程出边 side 对应本机入边位置（enterPos 以「从该边进入」计算）。
				hx, hy := enterPos(side, m.remoteX, m.remoteY, m.screen)
				m.focus = m.selfID
				return Result{Suppress: true, Leave: leave, Target: old, Home: true, HomeX: hx, HomeY: hy}
			}
		}
	}

	fwd := ev
	return Result{Suppress: true, Forward: &fwd, Target: m.focus}
}

// ModifierKeys 当前按下的逻辑键。
func (m *Machine) ModifierKeys() []int {
	m.mu.Lock()
	defer m.mu.Unlock()
	out := make([]int, 0, len(m.modsDown))
	for k := range m.modsDown {
		out = append(out, k)
	}
	return out
}

// ClearModifiers 清空修饰键记录。
func (m *Machine) ClearModifiers() {
	m.mu.Lock()
	m.modsDown = map[int]bool{}
	m.mu.Unlock()
}

func edgeSide(x, y float64, s Screen) layout.Side {
	const pad = 2.0
	if s.Width <= 0 || s.Height <= 0 {
		return ""
	}
	if x >= s.Width-pad {
		return layout.Right
	}
	if x <= pad {
		return layout.Left
	}
	if y <= pad {
		return layout.Up
	}
	if y >= s.Height-pad {
		return layout.Down
	}
	return ""
}

func enterPos(side layout.Side, cx, cy float64, s Screen) (x, y float64) {
	x, y = cx, cy
	switch side {
	case layout.Right:
		x = 2
	case layout.Left:
		x = s.Width - 3
	case layout.Down:
		y = 2
	case layout.Up:
		y = s.Height - 3
	}
	return clamp(x, 0, s.Width-1), clamp(y, 0, s.Height-1)
}

func clamp(v, lo, hi float64) float64 {
	if v < lo {
		return lo
	}
	if v > hi {
		return hi
	}
	return v
}
