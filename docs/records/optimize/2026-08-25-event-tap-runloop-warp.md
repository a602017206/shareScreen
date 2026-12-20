# 优化记录：M2 Event Tap RunLoop 与回家 Warp

| 项 | 内容 |
|----|------|
| 日期 | 2026-08-25 |
| 状态 | 已落地 |
| 关联 | M2 键鼠 Focus；bug `2026-08-13-cgo-pointer-panic` |

## 背景

1. Event Tap 挂在 `CFRunLoopGetMain()` 上时，若 `Start` 在非主线程调用，钩子可能收不到事件。  
2. 焦点从邻居回到本机后未 Warp 光标，依赖下一次本地移动才「看起来」回来。

## 方案

1. **专用 OS 线程** `LockOSThread` + 自有 `CFRunLoopRun`；`Stop` 时 `CFRunLoopStop` 并等待清理完成。  
2. Focus `Result` 增加 `HomeX/HomeY`；Engine 回家后调用 `WarpCursor`。  
3. macOS：`CGWarpMouseCursorPosition`；Windows：`SetCursorPos`。

## 验证

- `go test ./internal/focus/`（含回家坐标断言）  
- `./scripts/build.sh` 启动无 panic  
