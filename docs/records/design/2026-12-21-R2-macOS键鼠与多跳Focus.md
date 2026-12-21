# 设计记录：R2 macOS 键鼠捕获/注入与多跳 Focus

| 项 | 内容 |
|----|------|
| 日期 | 2026-12-21 |
| 作者 | Antigravity |
| 状态 | 已采纳 |
| 关联 | [rust-tauri-rewrite-plan.md](../../rust-tauri-rewrite-plan.md) R2、[design-lan-input-sharing.md](../../design-lan-input-sharing.md) §3.3 / §4.2 |

## 背景

在 R1 打通 QUIC 会话与集群发现后，R2 需要落地 macOS 键鼠捕获与注入、多跳 Focus 状态机、真实显示器几何信息交换以及布局跨机同步，并解决 Go 原型阶段遗留的输入缺陷。

## 方案

1. **二进制输入协议（`crates/proto/src/input.rs`）**
   - 强类型 `LogicalKey`、`MouseButton`、`InputKind` 与带 `epoch` 的 `InputEvent`，使用 8 字节帧头 + `postcard` 在 `StreamKind::Input` 专用 QUIC 单向流上传输，替代 JSON。
2. **多跳 Focus 与真实分辨率比例映射（`crates/core/src/focus.rs`）**
   - `FocusMachine` 记录集群内各设备的真实 `ScreenSize`（由 `Hello` / `ClusterSync` 交换），穿越边界时按比例换算另一侧屏幕的入口坐标。
   - 支持 `self -> B -> C` 多跳连续穿越，在离开每个节点前自动释放已按下的修饰键并发送 `FocusLeave`。
3. **布局持久化与集群同步（`crates/core`、`crates/net`、`crates/node`）**
   - `LayoutGraph` 增加单调递增 `version` 字段，持久化到 `layout.json` 并通过 `ControlMessage::LayoutSync` 广播全集群。
4. **macOS 捕获/注入与光标隐藏解耦（`crates/input/src/macos.rs`）**
   - 枚举真实活跃显示器列表（`CGGetActiveDisplayList` + `CGDisplayBounds` + `CGDisplayPixelsWide`）。
   - `CGEventTapCreate` 运行在专用 OS 线程的 `CFRunLoopRun` 中；补齐 `kCGEventFlagsChanged` 处理，完整捕获 `Shift`/`Control`/`Option`/`Command`/`CapsLock` 状态变化。
   - 注入端跟踪按下的鼠标键与修饰键，鼠标按下移动时生成 `Left/Right/OtherMouseDragged`，键盘注入附带当前修饰 flags，并通过 `kCGEventSourceUserData` 标记防回环。
   - 焦点在远程时调用 `CGAssociateMouseAndMouseCursorPosition(false)` + `CGDisplayHideCursor`，切回本机时恢复显示并 `CGWarpMouseCursorPosition` 精准定位。
5. **非阻塞编排与权限引导（`crates/node`、`src-tauri`、`ui/`）**
   - 本地捕获回调内仅执行同步 `FocusMachine` 决策，通过有界 `mpsc::channel` 投递网络发送与状态通知，绝不阻塞钩子线程。
   - 新增 `disable_input_capture`、`prompt_input_permission`、`get_displays` 命令及前端启停、权限引导与显示器展示。

## 验证

- `npm --prefix ui run check` && `npm --prefix ui run build`
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`（含 `FocusMachine` 不同分辨率比例穿越与 `A -> B -> C` 多跳单测、macOS 键码双向往返测试、`Node` 布局持久化测试）

## 已知限制

- 两台 macOS 物理真机的辅助功能授权、实测光标手感与 P95 延迟基线待真机联调补录。
- Windows 真实输入捕获与注入将在 R3 落地。

## 修订

| 日期 | 说明 |
|------|------|
| 2026-12-21 | 初稿：完成 R2 macOS 键鼠、多跳 Focus 与布局同步 |
