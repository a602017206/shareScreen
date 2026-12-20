# 文档中心

本目录为 shareScreen（局域网键鼠共享 / 跨机拖拽）的**唯一文档留存区**。  
全局约定：**中文交互**；产品界面默认中文，并保留 i18n 能力；平台优先 **macOS、Windows**，Linux 后置。

## 核心文档

| 文档 | 说明 |
|------|------|
| [design-lan-input-sharing.md](./design-lan-input-sharing.md) | 总体设计与产品语义（角色、协议、安全、范围） |
| [rust-tauri-rewrite-plan.md](./rust-tauri-rewrite-plan.md) | **当前主计划**：Rust + Tauri v2 重构规划与 R0–R7 里程碑 |
| [standards-supplement.md](./standards-supplement.md) | 项目补充规范（Tauri v2 + Svelte 5 + 平台层 `unsafe`） |
| [development-plan.md](./development-plan.md) | 原 Go + Wails v2 开发计划（已由 Rust 重构规划取代，留档） |
| [development-process.md](./development-process.md) | 开发流程、文档留存、质量门禁 |
| [i18n.md](./i18n.md) | 国际化约定（默认 zh-CN） |

## 过程留存（按类型归档）

| 目录 | 用途 |
|------|------|
| [records/design/](./records/design/) | 专项设计、方案变更 |
| [records/optimize/](./records/optimize/) | 性能与体验优化记录 |
| [records/bugs/](./records/bugs/) | Bug 分析与修复记录 |
| [records/decisions/](./records/decisions/) | 架构/产品决策（ADR） |
| [records/releases/](./records/releases/) | 版本发布说明 |

> **强制要求**：凡设计、优化、Bug 修复、重要决策，合并代码前必须在对应目录留下记录。细则见 [development-process.md](./development-process.md)。

## 修订索引

重大变更请同步更新本页表格，并在各文档「修订历史」中追加一行。
