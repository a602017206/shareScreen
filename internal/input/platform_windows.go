//go:build windows

package input

import "shareScreen/internal/input/windows"

// NewPlatform 返回 Windows 实现。
func NewPlatform() Platform {
	return windows.New()
}
