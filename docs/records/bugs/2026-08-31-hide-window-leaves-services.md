# Bug 记录：关窗口后后台发现/会话仍运行

| 项 | 内容 |
|----|------|
| 日期 | 2026-08-31 |
| 状态 | 已修复 |
| 严重级别 | 中 |
| 平台 | 全平台 |
| 版本 | 0.3.x |

## 现象

点击窗口关闭后，进程仍在，mDNS / UDP 广播 / TLS 监听继续占用资源。

## 根因

`HideWindowOnClose: true` 仅隐藏窗口，不触发退出与 `OnShutdown`，节点未 `Stop`。

## 修复

1. `HideWindowOnClose: false`（托盘常驻未完成前，关窗即退出）。  
2. `OnBeforeClose` 同步 `node.Stop()`，再走 `OnShutdown` 兜底。  

## 验证

关闭窗口后活动监视器中不应再有 `shareScreen`；`:17890` / 广播端口应释放。
