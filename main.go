package main

import (
	"embed"
	"log"

	"github.com/wailsapp/wails/v2"
	"github.com/wailsapp/wails/v2/pkg/menu"
	"github.com/wailsapp/wails/v2/pkg/menu/keys"
	"github.com/wailsapp/wails/v2/pkg/options"
	"github.com/wailsapp/wails/v2/pkg/options/assetserver"
	"github.com/wailsapp/wails/v2/pkg/options/mac"
	"github.com/wailsapp/wails/v2/pkg/runtime"
)

//go:embed all:frontend/dist
var assets embed.FS

func main() {
	app := NewApp()

	appMenu := menu.NewMenu()
	fileMenu := appMenu.AddSubmenu("文件")
	fileMenu.AddText("显示主窗口", keys.CmdOrCtrl("1"), func(_ *menu.CallbackData) {
		if app.ctx != nil {
			runtime.WindowShow(app.ctx)
			runtime.WindowUnminimise(app.ctx)
		}
	})
	fileMenu.AddSeparator()
	fileMenu.AddText("退出", keys.CmdOrCtrl("q"), func(_ *menu.CallbackData) {
		if app.ctx != nil {
			runtime.Quit(app.ctx)
		}
	})

	helpMenu := appMenu.AddSubmenu("帮助")
	helpMenu.AddText("关于", nil, func(_ *menu.CallbackData) {
		if app.ctx != nil {
			_, _ = runtime.MessageDialog(app.ctx, runtime.MessageDialogOptions{
				Type:    runtime.InfoDialog,
				Title:   "关于",
				Message: "局域网键鼠共享 — 骨架版本 0.1.0\n仅局域网，不含远程桌面与公网能力。",
			})
		}
	})

	err := wails.Run(&options.App{
		Title:             "局域网键鼠共享",
		Width:             960,
		Height:            680,
		MinWidth:          720,
		MinHeight:         480,
		HideWindowOnClose: false, // 关窗口即退出，同步停掉发现/会话等后台服务（托盘常驻后续再开）
		AssetServer: &assetserver.Options{
			Assets: assets,
		},
		BackgroundColour: &options.RGBA{R: 245, G: 246, B: 248, A: 1},
		OnStartup:        app.startup,
		OnDomReady:       app.domReady,
		OnBeforeClose:    app.beforeClose,
		OnShutdown:       app.shutdown,
		Bind: []interface{}{
			app,
		},
		Menu: appMenu,
		Mac: &mac.Options{
			TitleBar:             mac.TitleBarDefault(),
			Appearance:           mac.NSAppearanceNameAqua,
			About: &mac.AboutInfo{
				Title:   "局域网键鼠共享",
				Message: "骨架版本 0.1.0",
			},
		},
	})
	if err != nil {
		log.Fatal(err)
	}
}
