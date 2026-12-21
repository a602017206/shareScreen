# 局域网键鼠共享（shareScreen）

Rust + Tauri v2 + Svelte 5 跨平台桌面应用（当前里程碑：R0 工程骨架，`0.4.0`）。  
仅局域网使用；不含远程桌面与公网中继。界面默认简体中文，保留 i18n。

## 文档

- [文档中心](docs/README.md)
- [Rust + Tauri v2 重构规划](docs/rust-tauri-rewrite-plan.md)
- [总体设计](docs/design-lan-input-sharing.md)
- [项目补充规范](docs/standards-supplement.md)
- [开发流程与文档留存](docs/development-process.md)

## 目录结构

```text
shareScreen/
├── Cargo.toml           # Rust Workspace（edition 2024）
├── crates/
│   ├── proto/           # 协议与前后端共享契约（纯逻辑）
│   ├── core/            # 配置、集群状态、布局图（纯逻辑，无 Tokio/平台依赖）
│   ├── net/             # 发现、证书与 QUIC 会话（R1）
│   ├── input/           # 平台键鼠捕获/注入与权限检测（R2/R3）
│   ├── transfer/        # 跨机文件分片与校验（R5）
│   ├── dnd/             # 平台拖拽感知（R5）
│   └── node/            # 运行时编排，对外提供统一业务入口
├── src-tauri/           # Tauri v2 桌面壳（二进制名 sharescreen、托盘、单实例、IPC）
├── ui/                  # Svelte 5 + TypeScript + Vite 前端
└── docs/                # 设计、规划与 records 留存
```

## 环境要求

- Rust stable（见 `rust-toolchain.toml`，本机 `1.100+`）
- Node.js 18.12+（推荐 Node 20）
- 平台依赖：macOS 需 Xcode Command Line Tools；Linux 需 `libwebkit2gtk-4.1-dev` 与 `libappindicator3-dev`

## 常用命令

```bash
# 安装前端依赖
npm --prefix ui install

# 前端类型检查与构建
npm --prefix ui run check
npm --prefix ui run build

# Rust 格式化、静态检查与单测
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 启动桌面端（开发模式需同时运行 Vite）
npm --prefix ui run dev
cargo run -p sharescreen-app --bin sharescreen
```

## 平台优先级

1. **macOS、Windows**（首发）
2. **Linux**（后置，见重构规划 R7）
