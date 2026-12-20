# Rust + Tauri v2 重构规划

| 项 | 内容 |
|----|------|
| 状态 | Active |
| 日期 | 2026-12-14 |
| 决策依据 | [ADR：改用 Rust + Tauri v2 重构](./records/decisions/2026-12-14-改用Rust与Tauri-v2重构.md) |
| 产品设计 | [design-lan-input-sharing.md](./design-lan-input-sharing.md)（范围、角色、协议语义不变） |
| 取代 | [development-plan.md](./development-plan.md) 的 M0–M7 技术实现部分；里程碑编号改为 R0–R7 |
| 开发规范 | `~/Documents/dev-standards`：通用 + Rust + Tokio + TypeScript；补充见 [standards-supplement.md](./standards-supplement.md) |

---

## 1. 目标与边界

**不变的**：仅局域网；多机键鼠共享、任意机热切换 Controller、跨机文件拖拽（MVP 落盘）；不做远程桌面与公网；macOS + Windows 首发，Linux 后置；UI 默认简体中文并保留 i18n；`docs/records/` 强制留存。

**改变的**：语言、桌面壳、传输层、工程结构；修复 Go 原型里已确认的输入缺陷（§3.2）。

**重构完成的定义**：R3 结束时 Rust 版功能覆盖并超过 Go 原型（Mac↔Win 双向穿越可日常使用），随后删除 `legacy/go/`。

---

## 2. 技术栈

| 领域 | 选型 | 说明 |
|------|------|------|
| 语言 | Rust stable（本机 1.100），edition 2024 | `rust-toolchain.toml` 固定 channel 与组件（rustfmt、clippy） |
| 异步 | Tokio（multi-thread） | 输入捕获回调在平台专用线程，经有界通道进入 Tokio |
| 桌面壳 | Tauri `~2.12` | 与 hahaNoteBook 一致，复用共享编译产物 |
| Tauri 插件 | tray-icon（内置）、global-shortcut、single-instance、autostart、notification、dialog | 托盘常驻、夺取主控热键、防多开 |
| 前端 | Svelte 5 + TypeScript + Vite（当前主版本）、`@tauri-apps/api` | 迁移现有 `App.svelte` 与 `locales/*.json` |
| 发现 | `mdns-sd`，UDP 广播兜底 | 服务名沿用 `_sharescreen._udp.local.` |
| 传输 | `quinn`（QUIC）+ `rustls` | 一条连接多条流：control 双向流、input 单向流、每个文件一条流；接口抽象 `Transport`，保留 TCP+TLS 回退 |
| 身份 | `rcgen` 自签设备证书 + 指纹固定 | 配对码握手后持久化对端指纹 |
| 序列化 | `serde` + `postcard`；帧头带协议版本 | 输入热路径不用 JSON |
| Windows 输入 | `windows` crate：Raw Input（鼠标相对位移）+ `WH_KEYBOARD_LL` + `SendInput` | 修复 Go 版 LL 鼠标钩子算增量卡边问题 |
| macOS 输入 | `objc2` / `objc2-core-graphics`：CGEventTap + CGEventPost | 处理 FlagsChanged、拖动事件、光标隐藏与解耦 |
| 配置存储 | `directories` + TOML/JSON | 信任列表、布局、热键、落盘目录、locale |
| 日志 | `tracing` + `tracing-subscriber`（滚动文件） | 去除敏感值；UI 可导出诊断包 |
| 测试 | `cargo test`、`proptest`（状态机/编解码）、Vitest（前端） | 纯逻辑 crate 不依赖平台 |

---

## 3. 现有资产处理

### 3.1 平移清单（按行为平移，不逐行翻译）

| Go 来源 | Rust 去向 | 处理方式 |
|---------|-----------|----------|
| `internal/protocol` 消息类型与输入事件 | `crates/proto` | 保留语义与字段名作为契约；编码改 postcard |
| `internal/focus/machine.go` + 测试 | `crates/core::focus` | 先平移测试用例，再实现；扩展为多跳邻接 |
| `internal/layout/graph.go` + 测试 | `crates/core::layout` | 布局改为集群同步对象，由 Layout Authority 写入 |
| `internal/cluster/state.go` + 测试 | `crates/core::cluster` | 补 Claim/Release/Handoff 与确定性选举 |
| `internal/input/keymap` | `crates/input::keymap` | 补标点、小键盘、扩展键、多媒体键；双向往返测试 |
| `internal/discovery`、`session`、`identity` | `crates/net` | 重新实现；保留配对码流程与指纹信任模型 |
| `frontend/src`（App.svelte、i18n、locales） | `ui/` | 拆分为页面组件；绑定改为 Tauri `invoke` / `listen` |
| `docs/` 全部 | 原地保留 | 主文档追加修订历史 |

### 3.2 必须在 Rust 版修复的已知缺陷（作为验收项）

1. macOS 未处理 `kCGEventFlagsChanged`，修饰键无法捕获/转发。
2. macOS 注入只发 `MouseMoved`，按住拖动、双击计数、修饰 flags 缺失。
3. 焦点在远端时本机光标未隐藏、未解耦，依赖边缘夹紧。
4. Windows 用 LL 鼠标钩子坐标差算位移，抑制后光标停在边缘导致位移丢失。
5. Windows `INPUT` 结构大小硬编码 40 字节；扩展键、多屏虚拟桌面坐标未处理。
6. Focus 只支持“本机 ↔ 邻居”两跳，不支持 A→B→C。
7. 远端屏幕尺寸用本机分辨率近似；需在握手中交换显示器信息。
8. 布局仅存本地，未在集群内同步。
9. 输入每帧双重 JSON 序列化。
10. 无托盘，关窗即退出。

### 3.3 Go 代码归档

R0 开始前先 `git init` 并提交 Go 基线（当前目录尚无版本控制），打标签 `go-prototype-final`；随后迁入 `legacy/go/`，从 Cargo workspace 与 CI 中排除，R3 验收后删除。`third_party/wails-v2`、`.gocache/`、`build/bin` 直接删除。

---

## 4. 目标目录结构

```text
shareScreen/
├── Cargo.toml                 # workspace，统一依赖版本与 lints
├── rust-toolchain.toml
├── crates/
│   ├── proto/                 # 协议类型、帧编解码、版本协商（纯逻辑）
│   ├── core/                  # cluster/epoch、layout、focus 状态机（纯逻辑，无 IO）
│   ├── net/                   # 发现、身份证书、配对、QUIC 会话、心跳
│   ├── input/                 # 捕获/注入/光标控制；src/macos.rs、src/windows.rs、src/linux.rs
│   ├── transfer/              # 文件分片、校验、临时文件、冲突策略（R5）
│   ├── dnd/                   # 平台拖拽感知与落盘提示（R5）
│   └── node/                  # 编排：把 net/input/core/transfer 连成运行时，对外暴露事件流
├── src-tauri/                 # Tauri 壳：命令、事件桥、托盘、热键、权限引导
│   ├── src/main.rs            # 二进制名 sharescreen
│   ├── capabilities/
│   └── tauri.conf.json
├── ui/                        # Svelte 5 + TS + Vite
│   └── src/{pages,components,lib,locales}
├── docs/
└── legacy/go/                 # 仅 R0–R3 期间存在
```

依赖方向：`proto ← core ← node`，`proto ← net ← node`，`input`、`transfer`、`dnd` 只被 `node` 依赖；`src-tauri` 只依赖 `node`。`core` 与 `proto` 禁止引入 Tokio 和平台 crate，保证可在任意平台单测。

---

## 5. 里程碑

| 里程碑 | 名称 | 主要交付 | 估时 | 退出标准 |
|--------|------|----------|------|----------|
| R0 | 工程骨架 | git 基线、workspace、Tauri 壳、托盘 + 单实例、UI 迁移、i18n、CI 三平台构建 | 1 周 | Mac/Win 本地包可启动，托盘常驻，中文界面可切英文 |
| R1 | 协议、集群与配对 | proto、core::cluster、net（mDNS + QUIC + 证书 + 配对码 + 心跳）、显示器信息交换 | 1.5–2 周 | 两台 Mac 或两台 Win 配对、重启后自动重连、掉线 3 次心跳判离线 |
| R2 | macOS 键鼠与 Focus | input::macos、core::focus 多跳、布局同步、权限引导页 | 2–3 周 | 两台 Mac 稳定穿越，修复 §3.2 的 1–3、6–9；记录一次 P95 延迟基线 |
| R3 | Windows 与互通 | input::windows（Raw Input + LL 键盘钩子 + SendInput）、键码双向表、三机布局 UI | 2 周 | Mac↔Win 双向穿越；修复 §3.2 的 4–5；删除 `legacy/go/` |
| R4 | Controller 热切换 | Claim/Release/Handoff、epoch 校验、掉线选举、KeepFocus/ReturnHome、全局热键 | 1.5 周 | 三机来回切换主控会话不中断；竞态用例进入 `proptest` |
| R5 | 跨机拖拽 MVP | transfer（独立 QUIC 流、SHA-256、临时文件、冲突策略）、dnd 拖出感知、进度 UI | 2–3 周 | Mac↔Win 拖文件落盘；≥100MB 一次成功；传输中键鼠无可感知卡顿 |
| R6 | 硬化与预发 | 多显示器、自动重连、权限清单、Windows 安装包、macOS 签名公证、诊断导出 | 1.5–2 周 | 预发布清单全绿，`records/releases/` 有说明 |
| R7 | Linux（后置） | X11：XInput2 + XTest；Wayland：libei / portal 调研 | 另排 | 不阻塞 R6 |

版本号：R0–R1 → 0.4.x，R2–R3 → 0.5.x，R4 → 0.6.x，R5 → 0.7.x，R6 → 0.8.x 预发（与 Go 原型的 0.3.x 区分）。

### R0 任务拆分（立即执行）

1. `git init`，提交 Go 基线并打标签；迁移到 `legacy/go/`，删除 `third_party/`、`.gocache/`、`build/bin/`。
2. 创建 workspace 与空 crate，配置 workspace lints（`unsafe_code` 仅允许在 `input`/`dnd`，`clippy::undocumented_unsafe_blocks = deny`）。
3. `src-tauri`：单实例、托盘菜单（显示主窗口 / 当前主控与焦点 / 退出），关窗隐藏到托盘。
4. `ui/`：升级到 Svelte 5 + Vite，拆分 overview / devices / layout / settings 页面，迁移 i18n 字典。
5. CI：GitHub Actions 矩阵（macos-latest、windows-latest、ubuntu-latest 仅编译 + 纯逻辑测试），跑 `cargo fmt --check`、`clippy -D warnings`、`cargo test`、前端 `check` 与 `build`。
6. 写设计记录 `records/design/2026-12-xx-R0-Rust工程骨架.md`。

---

## 6. 关键设计要点（细节进各里程碑设计记录）

1. **输入线程模型**：平台钩子运行在独立 OS 线程（macOS 自有 CFRunLoop，Windows 消息循环），回调只做转换与“是否抑制”的同步决策；决策所需状态（当前 Focus、是否在边缘）用原子量或无锁快照读取，事件经有界通道送入 Tokio。回调内禁止阻塞与分配大对象。
2. **抑制决策同步化**：Focus 状态机的边缘判断必须在回调线程内同步完成（系统要求立即返回是否吞掉事件），网络发送异步进行。
3. **epoch 贯穿**：所有 input 帧带 epoch；接收方丢弃旧 epoch；Controller 变更走 control 流并广播确认。
4. **流隔离**：input 使用 QUIC 不可靠数据报或高优先级单向流（R1 实测后定），file 每个传输一条低优先级流。
5. **权限引导**：macOS 辅助功能 / 输入监控检测与跳转放在 `src-tauri`，UI 显示中文步骤；Windows 提示无法控制管理员窗口（UIPI）。
6. **安全**：未配对设备不建立 input/file 流；文件名净化、禁止 `..`、限制目录深度；配对窗口 60 秒。

---

## 7. 本机构建与磁盘约定

- 全局 `~/.cargo/config.toml` 已设置 `target-dir = ~/.cargo/shared-target` 与 `profile.dev.debug = "line-tables-only"`；本项目不再单独配置 target 目录。
- 二进制与 `[[bin]]` 名统一用 `sharescreen*` 前缀，避免与 hahaNoteBook 的 `server`、`qingjian` 冲突。
- 脚本与测试读取可执行文件时使用 `cargo metadata` 返回的 `target_directory`，不硬编码 `target/`。
- Tauri 及插件版本优先与 hahaNoteBook 保持一致，升级时两边同步，以最大化共享产物命中。
- 定期执行 `cargo sweep -t 30`（需 `cargo install cargo-sweep`）清理共享目录中 30 天未用产物。

---

## 8. 风险

| 风险 | 影响 | 应对 |
|------|------|------|
| Rust 上手成本 | R0–R2 偏慢 | 纯逻辑 crate 先行，平台层参考 lan-mouse 等开源实现；clippy 严格模式早发现问题 |
| macOS 权限与公证 | R2/R6 延期 | R0 即做权限检测壳；R6 预留缓冲 |
| QUIC/UDP 被防火墙拦截 | 无法连接 | 首次运行引导放行；`Transport` 抽象保留 TCP+TLS 回退 |
| 回调线程与异步运行时交互 | 输入卡顿、死锁 | 回调只读快照 + 有界通道；R2 记录延迟基线 |
| Windows UIPI / 安全桌面 | 管理员窗口与锁屏无法注入 | 文档说明限制；R6 评估以服务方式运行的必要性 |
| 拖拽跨 OS 语义差异 | R5 拉长 | 坚持落盘 MVP，精确投放列为增强 |

---

## 9. 修订历史

| 版本 | 日期 | 说明 |
|------|------|------|
| 0.1 | 2026-12-14 | 初稿：Rust + Tauri v2 技术栈、资产平移、R0–R7 里程碑、本机构建约定 |
