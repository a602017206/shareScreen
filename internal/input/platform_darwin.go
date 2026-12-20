//go:build darwin

package input

import "shareScreen/internal/input/darwin"

// NewPlatform 返回 macOS 实现。
func NewPlatform() Platform {
	return darwin.New()
}
