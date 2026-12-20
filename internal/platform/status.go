package platform

import "runtime"

// Status 描述当前平台在本产品中的支持态势（骨架占位）。
type Status struct {
	OS              string `json:"os"`
	Supported       bool   `json:"supported"`
	InputReady      bool   `json:"inputReady"`
	DragDropReady   bool   `json:"dragDropReady"`
	Message         string `json:"message"`
}

// CurrentStatus 返回本机平台状态摘要。
func CurrentStatus() Status {
	switch runtime.GOOS {
	case "darwin":
		return Status{
			OS:            "macOS",
			Supported:     true,
			InputReady:    true,
			DragDropReady: false,
			Message:       "macOS 键鼠 Focus 已可用：请授予辅助功能权限，配对后设置布局并启用捕获。",
		}
	case "windows":
		return Status{
			OS:            "Windows",
			Supported:     true,
			InputReady:    false,
			DragDropReady: false,
			Message:       "Windows 已支持 LL Hook 捕获与 SendInput 注入；请在真机验证 Focus 穿越。",
		}
	case "linux":
		return Status{
			OS:            "Linux",
			Supported:     false,
			InputReady:    false,
			DragDropReady: false,
			Message:       "Linux 已后置（计划 M7），当前仅可运行壳与集群联调预留。",
		}
	default:
		return Status{
			OS:            runtime.GOOS,
			Supported:     false,
			InputReady:    false,
			DragDropReady: false,
			Message:       "当前操作系统不在首发支持范围。",
		}
	}
}
