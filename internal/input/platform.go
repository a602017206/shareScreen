package input

import (
	"shareScreen/internal/protocol"
)

// Capturer 本机输入捕获。
type Capturer interface {
	Start(handler func(ev protocol.InputEvent, cursorX, cursorY float64, suppress *bool)) error
	Stop() error
	ScreenSize() (w, h float64)
}

// Injector 本机输入注入。
type Injector interface {
	Inject(ev protocol.InputEvent) error
	// WarpCursor 将本机光标移到像素坐标（回家穿越时用）。
	WarpCursor(x, y float64) error
}

// Platform 当前平台实现。
type Platform interface {
	Capturer
	Injector
	Name() string
	// CheckPermission 返回中文提示；空字符串表示可用。
	CheckPermission() string
}
