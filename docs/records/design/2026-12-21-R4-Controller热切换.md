# 设计记录：R4 Controller 热切换与确定性选举

| 项 | 内容 |
|----|------|
| 日期 | 2026-12-21 |
| 作者 | Antigravity |
| 状态 | 已采纳 |
| 关联 | [rust-tauri-rewrite-plan.md](../../rust-tauri-rewrite-plan.md) R4、[design-lan-input-sharing.md](../../design-lan-input-sharing.md) §4.3 |

## 背景

前三个里程碑已打通 QUIC 集群、macOS/Windows 键鼠适配与多跳 Focus。R4 需要实现任意在线设备在不中断会话的前提下热切换 Controller，包含主动夺取（Claim）、指定移交（Handoff）、掉线确定性选举、KeepFocus / ReturnHome 焦点策略以及全局快捷键。

## 方案

1. **协议与策略模型（`crates/proto/src/lib.rs`）**
   - 新增 `FocusSwitchPolicy`（`KeepFocus` 默认 / `ReturnHome`）。
   - `ControlMessage` 增加 `ControllerClaim` 与 `ControllerHandoff`，均携带单调递增 `epoch` 与策略字段。
2. **epoch 仲裁与确定性掉线选举（`crates/core/src/lib.rs`、`focus.rs`）**
   - `ClusterState::begin_local_claim` / `begin_local_handoff` / `apply_controller_switch`：高 `epoch` 优先；同 `epoch` 并发抢占按 `controller_id` 字典序较小者打破平局；旧 `epoch` 拒绝（含输入流侧 `ev.epoch < current_epoch` 拦截）。
   - `ClusterState::set_online(dropped, false)`：若掉线者为主控，所有存活节点在剩余在线成员中按 `device_id` 字典序最小者选出唯一新主控并递增 `epoch`，避免脑裂。
   - `FocusMachine::sync_focus` 支持新主控在 `KeepFocus` 模式下无缝接管原焦点所在设备。
3. **热切换编排（`crates/net`、`crates/node`）**
   - `SessionManager::broadcast_control` 向全部已信任在线节点广播 `ControllerClaim` / `ControllerHandoff`。
   - `Node::claim_controller` / `handoff_controller` 自动启停本机捕获：失去主控时释放本机修饰键并按策略决定是否保持集群焦点；成为主控且已获权限时自动启动捕获并同步光标隐藏状态。
4. **全局快捷键与 UI（`src-tauri`、`ui/`）**
   - 桌面端集成 `tauri-plugin-global-shortcut`（默认 `CommandOrControl+Shift+S`，可在设置页修改并持久化）。
   - 概览页提供「夺取主控」按钮，设备页为已连接设备提供「移交主控」按钮，设置页支持配置焦点策略与全局热键。

## 验证

- `npm --prefix ui run check` && `npm --prefix ui run build`
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`（覆盖 KeepFocus/ReturnHome 移交、旧 epoch 拒绝、同 epoch 平局裁决、主控掉线确定性选举、Node 策略/热键持久化与 Claim）

## 已知限制

- “本地物理输入自动抢占（非主控检测到本地按键即自动 Claim）”按设计文档 §10 R6 原则默认关闭，R4 优先交付显式按钮 + 全局热键夺取，后续按需开放开关。
- 多机真机连续热切换压测待真机环境补录。

## 修订

| 日期 | 说明 |
|------|------|
| 2026-12-21 | 初稿：完成 R4 Claim/Handoff/选举、策略配置与全局热键 |
