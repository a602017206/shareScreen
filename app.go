package main

import (
	"context"
	"fmt"
	"os"
	goruntime "runtime"

	"shareScreen/internal/config"
	"shareScreen/internal/node"
	"shareScreen/internal/platform"

	"github.com/wailsapp/wails/v2/pkg/runtime"
)

// App 是暴露给前端的应用绑定入口。
type App struct {
	ctx    context.Context
	config *config.Store
	node   *node.Node
}

// NewApp 创建应用实例。
func NewApp() *App {
	return &App{
		config: config.NewStore(),
	}
}

func (a *App) startup(ctx context.Context) {
	a.ctx = ctx
	_ = a.config.Load()

	n, err := node.Start(ctx, func() {
		if a.ctx != nil {
			runtime.EventsEmit(a.ctx, "cluster:changed")
		}
	})
	if err != nil {
		fmt.Fprintf(os.Stderr, "节点启动失败: %v\n", err)
		return
	}
	a.node = n
}

func (a *App) domReady(ctx context.Context) {
	a.ctx = ctx
}

// beforeClose 在窗口关闭前同步停掉节点后台（发现/会话/捕获），避免进程残留。
// 返回 false 表示允许关闭并继续走 OnShutdown。
func (a *App) beforeClose(ctx context.Context) (prevent bool) {
	a.stopNode()
	return false
}

func (a *App) shutdown(ctx context.Context) {
	a.stopNode()
	_ = a.config.Save()
}

func (a *App) stopNode() {
	if a.node == nil {
		return
	}
	a.node.Stop()
	a.node = nil
}

// AppInfo 返回给前端的基础信息。
type AppInfo struct {
	Name        string `json:"name"`
	Version     string `json:"version"`
	Platform    string `json:"platform"`
	Locale      string `json:"locale"`
	Description string `json:"description"`
}

// GetAppInfo 获取应用基础信息。
func (a *App) GetAppInfo() AppInfo {
	locale := a.config.Locale()
	if locale == "" {
		locale = "zh-CN"
	}
	return AppInfo{
		Name:        "局域网键鼠共享",
		Version:     "0.3.0",
		Platform:    goruntime.GOOS,
		Locale:      locale,
		Description: "局域网键鼠共享与跨机文件拖拽",
	}
}

// GetPlatformStatus 返回当前平台能力占位状态。
func (a *App) GetPlatformStatus() platform.Status {
	return platform.CurrentStatus()
}

// SetLocale 设置界面语言。
func (a *App) SetLocale(locale string) string {
	a.config.SetLocale(locale)
	_ = a.config.Save()
	return a.config.Locale()
}

// GetLocale 获取当前语言。
func (a *App) GetLocale() string {
	locale := a.config.Locale()
	if locale == "" {
		return "zh-CN"
	}
	return locale
}

// GetClusterStatus 集群状态。
func (a *App) GetClusterStatus() node.StatusView {
	if a.node == nil {
		return node.StatusView{}
	}
	return a.node.Status()
}

// ListDevices 设备列表。
func (a *App) ListDevices() []node.DeviceView {
	if a.node == nil {
		return []node.DeviceView{}
	}
	return a.node.Devices()
}

// BeginPairing 生成本机配对码。
func (a *App) BeginPairing() (node.StatusView, error) {
	if a.node == nil {
		return node.StatusView{}, fmt.Errorf("节点未启动")
	}
	return a.node.BeginPairing()
}

// CancelPairing 取消配对。
func (a *App) CancelPairing() node.StatusView {
	if a.node == nil {
		return node.StatusView{}
	}
	return a.node.CancelPairing()
}

// PairWithDevice 输入对方配对码进行配对。
func (a *App) PairWithDevice(deviceID, code string) error {
	if a.node == nil {
		return fmt.Errorf("节点未启动")
	}
	return a.node.PairWith(deviceID, code)
}

// ConnectDevice 连接已信任设备。
func (a *App) ConnectDevice(deviceID string) error {
	if a.node == nil {
		return fmt.Errorf("节点未启动")
	}
	return a.node.ConnectTrusted(deviceID)
}

// GetLayout 获取屏幕布局。
func (a *App) GetLayout() map[string]map[string]string {
	if a.node == nil {
		return map[string]map[string]string{}
	}
	return a.node.GetLayout()
}

// SetLayoutNeighbor 设置邻居方向 left/right/up/down。
func (a *App) SetLayoutNeighbor(neighborID, side string) error {
	if a.node == nil {
		return fmt.Errorf("节点未启动")
	}
	return a.node.SetLayoutNeighbor(neighborID, side)
}

// ClearLayout 清空布局。
func (a *App) ClearLayout() error {
	if a.node == nil {
		return fmt.Errorf("节点未启动")
	}
	return a.node.ClearLayout()
}

// EnableInputCapture 启用键鼠捕获。
func (a *App) EnableInputCapture() error {
	if a.node == nil {
		return fmt.Errorf("节点未启动")
	}
	return a.node.EnableInputCapture()
}
