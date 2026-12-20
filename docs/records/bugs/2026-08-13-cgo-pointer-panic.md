# Bug 记录：启动时 cgo pointer panic

| 项 | 内容 |
|----|------|
| 日期 | 2026-08-13 |
| 状态 | 已修复 |
| 严重级别 | 致命 |
| 平台 | macOS |
| 版本 | 0.3.0 |

## 现象

运行 `./build/bin/shareScreen` 立即 panic：

`runtime error: cgo argument has Go pointer to unpinned Go pointer`

栈落在 `internal/input/darwin.(*Platform).Start`。

## 根因

`CGEventTapCreate` 的 `refcon` 传入了 `*Platform`（内含 Go function 等指针），违反 cgo 指针传递规则。

## 修复方案

1. `refcon` 传 `nil`，回调统一走包内 `global *Platform`。  
2. 捕获改为需用户在「布局」页显式「启用键鼠捕获」，避免启动即建 Tap。

## 回归测试

重新 `./scripts/build.sh` 后启动应不再 panic；启用捕获前需已授予辅助功能权限。
