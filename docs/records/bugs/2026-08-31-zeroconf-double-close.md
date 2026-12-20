# Bug 记录：启动时 zeroconf close of closed channel

| 项 | 内容 |
|----|------|
| 日期 | 2026-08-31 |
| 状态 | 已修复 |
| 严重级别 | 致命 |
| 平台 | macOS（亦影响其它平台） |
| 版本 | 0.3.x |

## 现象

客户端窗口闪一下即退出，日志：

`panic: close of closed channel`  
栈在 `github.com/grandcat/zeroconf.(*LookupParams).done` ← `mainloop` ← `Browse`。

## 根因

`browseMDNS` 对**同一个** `entries` channel 循环调用 `Browse`，且 `Browse` 返回后立刻 `cancel()`。  
该库在上下文结束时会 `close(entries)` 并 `shutdown` Resolver；第二次 close 即 panic。

## 修复

每次浏览新建 Resolver 与 entries channel；等 `browseCtx.Done()` 后再进入下一轮；由库关闭 channel，消费协程 `range` 退出。

## 回归测试

`go test ./internal/discovery/ -run TestBrowseMDNS`
