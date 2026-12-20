//go:build !darwin && !windows

package input

import (
	"fmt"

	"shareScreen/internal/protocol"
)

type stub struct{}

func NewPlatform() Platform { return stub{} }

func (stub) Name() string { return "unsupported" }
func (stub) CheckPermission() string {
	return "当前平台键鼠适配尚未启用（Linux 后置）。"
}
func (stub) Start(func(protocol.InputEvent, float64, float64, *bool)) error {
	return fmt.Errorf("不支持")
}
func (stub) Stop() error { return nil }
func (stub) ScreenSize() (float64, float64) { return 1920, 1080 }
func (stub) Inject(protocol.InputEvent) error { return fmt.Errorf("不支持") }
func (stub) WarpCursor(float64, float64) error { return nil }
