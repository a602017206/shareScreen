# ADR：改用 Rust + Tauri v2 重构

| 项 | 内容 |
|----|------|
| 日期 | 2026-12-14 |
| 状态 | 已采纳 |
| 决策人 | 项目负责人 |
| 取代 | [design-lan-input-sharing.md](../../design-lan-input-sharing.md) §3.1 应用框架与语言、§11 决策 1–2 |

## 背景

Go + Wails v2 版本完成 M0–M1 及 M2/M3 原型（约 4,400 行 Go、900 行前端），M4–M7 未开始。实践中暴露的问题：

1. 桌面壳与 macOS 输入都依赖 CGO，无法单机交叉编译；已出现 cgo 指针 panic、手工链接系统框架、vendor 整个 Wails 源码并绕开 `wails build` 等工程摩擦。
2. Wails v2 缺少托盘、全局热键、单实例等能力，导致“关窗即退出”的妥协（见 `records/bugs/2026-08-31-hide-window-leaves-services.md`）。
3. 后续 M5 跨机拖拽要接 Windows COM/OLE 与 macOS AppKit，M7 要接 Wayland portal/libei，用 Go 调用成本高；高频输入回调中的 CGO 跨界开销与 GC 停顿也不理想。

## 决策

1. 核心与平台层改用 **Rust（stable，edition 2024）**，异步运行时使用 **Tokio**。
2. 桌面壳改用 **Tauri v2**，版本与本机 hahaNoteBook 对齐（`tauri ~2.12`），以复用全局共享编译产物。
3. 前端保留 **Svelte + TypeScript + Vite** 与现有 i18n 字典，升级到 Svelte 5 / Vite 当前主版本。
4. 传输层改用 **QUIC（quinn + rustls）**，以独立流承载 control / input / file，替代 TCP + TLS + yamux。
5. 产品范围、角色模型（Controller / Focus / epoch）、平台优先级与文档留存制度**保持不变**。

## 理由

- Rust 无 CGO 边界，可直接使用微软官方 `windows` crate、`objc2` 系列 crate 及 Linux 的 libei/portal 绑定；无 GC，适合输入热路径。
- Tauri v2 官方提供托盘、全局热键、单实例、自启动、通知插件及多平台安装包。
- 现存代码量小，沉没成本低；纯逻辑（协议语义、Focus 状态机、布局图、键码表、epoch 规则）可按测试用例平移。
- QUIC 流之间没有队头阻塞，直接满足设计 R5/R7“文件传输不得阻塞键鼠”的要求。

## 后果

- Go 代码在 R0 阶段迁入 `legacy/go/` 仅供参考，R3 达到功能对齐后删除；不再修 Go 版缺陷。
- 新增 Rust 工具链依赖；本机通过 `~/.cargo/config.toml` 共享 `target-dir`，二进制命名为 `sharescreen`，避免与其他项目的 `server` 等同名产物互相覆盖。
- QUIC 走 UDP，Windows 防火墙与部分企业网络需单独验证，保留回退到 TCP + TLS 的接口抽象。
- 开发规范采用 `~/Documents/dev-standards`（通用、Rust、Tokio、TypeScript 专题），Tauri 与 Svelte 部分见 [standards-supplement.md](../../standards-supplement.md)。

## 废止条件

- Tauri v2 在 macOS 或 Windows 上无法满足全局输入捕获与透明覆盖窗口需求且无可行替代；或
- QUIC 在目标网络环境普遍不可用，且 TCP 回退方案无法满足 P95 < 20ms。
