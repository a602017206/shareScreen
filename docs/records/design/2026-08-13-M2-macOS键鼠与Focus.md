# 设计记录：M2 macOS 键鼠与 Focus

| 项 | 内容 |
|----|------|
| 日期 | 2026-08-13 |
| 作者 | Auto |
| 状态 | 已采纳 |
| 关联 | [development-plan.md](../../development-plan.md) M2 |

## 背景

在 M1 配对/会话基础上，实现 Controller 侧键鼠捕获、边缘穿越切换 Focus、经 input 流转发，以及对端注入。

## 方案

1. **layout.Graph**：设备邻接（左/右/上/下），双向边，持久化 `layout.json`。  
2. **focus.Machine**：本机焦点 + 远程虚拟光标；出边穿越 / 回边回家；Leave 时清理修饰键。  
3. **macOS**：`CGEventTap` 捕获（需辅助功能权限），`CGEventPost` 注入；逻辑键码表 `input/keymap`。  
4. **Windows**：M2 占位，完整实现放 M3。  
5. **会话**：yamux `StreamInput`；仅 Controller 启捕获；非 Controller 只注入。  
6. **UI**：布局页设置邻居、启用捕获；概览显示焦点。

## 验证

1. `go test ./...`  
2. `./scripts/build.sh`  
3. 两台 Mac：配对 → 设右侧邻居 → 启用捕获 → 光标移出右边缘  

## 已知限制

- 远程屏幕尺寸暂用本机尺寸近似  
- 需授予辅助功能权限，否则无法建 Tap  

## 修订

| 日期 | 说明 |
|------|------|
| 2026-08-13 | 初稿 |
| 2026-08-25 | Event Tap 改专用 RunLoop；回家 WarpCursor |
