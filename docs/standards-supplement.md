# 项目补充规范（Tauri v2 + Svelte 5）

| 项 | 内容 |
|----|------|
| 状态 | Active |
| 日期 | 2026-12-14 |
| 基础规范 | `~/Documents/dev-standards`（通用 + Rust + Tokio + TypeScript） |
| 适用范围 | 本仓库 `src-tauri/` 与 `ui/`（补充通用规范库中暂缺的 Tauri v2 与 Svelte 5 约定） |

---

## 1. Tauri v2 后端（`src-tauri/`）

### 目录与职责边界
- `src-tauri/` **只做桌面壳**：窗口、托盘、全局热键、权限检测/引导、IPC 命令与事件转发；禁止把协议、状态机、文件传输或 OS 输入捕获实现塞进 `src-tauri/`。
- 所有业务能力通过 `crates/node` 暴露；`src-tauri/src/commands/` 按功能拆模块（如 `cluster.rs`、`layout.rs`、`input.rs`、`settings.rs`），每个命令函数做参数校验并调用 `node`，返回可序列化的结构化错误（`Result<T, UiError>`），不直接向前端返回裸 `String` 或 `unwrap()`。
- 二进制名固定为 `sharescreen`（与全局共享 `target-dir` 中其他项目的 `server`、`qingjian` 隔离）。

### 线程与异步
- `#[tauri::command]` 涉及 IO、锁等待或系统调用时使用 `async fn`，避免阻塞主线程事件循环；平台钩子线程不直接操作 Tauri `WebviewWindow`，统一经 `node` 事件流转发。
- 后台状态变化通过 `AppHandle::emit` 推送节流后的快照或增量事件，禁止把高频鼠标事件（1000Hz）推给 WebView。

### 权限与安全
- 最小化 `src-tauri/capabilities/` 权限声明，只开启实际用到的插件权限。
- 涉及文件落盘、配对、导入路径等全部在 Rust 侧校验（路径净化、禁止 `..`），不信任前端入参。

### 目录与注释验收
- 新增 IPC 命令须同步更新：Rust 侧 `///` 契约注释（入参、返回、错误）、前端 `ui/src/lib/ipc.ts` 类型封装、对应前端调用处。
- 变更前后端契约（字段名、事件名）时先更新契约定义并检查两端类型一致。

---

## 2. Svelte 5 + TypeScript 前端（`ui/`）

### 目录划分
```text
ui/src/
├── lib/
│   ├── ipc.ts          # 唯一允许调用 @tauri-apps/api 的边界层（含浏览器预览降级）
│   ├── i18n.ts         # 语言包加载与 t()
│   └── types.ts        # 与 Rust serde 对齐的 TS 类型
├── pages/              # 按标签页拆分：Overview / Devices / Layout / Settings
├── components/         # 可复用展示组件
└── locales/            # zh-CN.json（默认）、en.json
```

### 编码约定
- 页面组件禁止直接 import `@tauri-apps/api`，统一走 `ui/src/lib/ipc.ts`，便于浏览器预览和单元测试 mock。
- 使用 Svelte 5 Runes（`$state` / `$derived` / `$effect` / `$props`），新代码不再混写旧式 `$:` 响应式语句。
- 所有用户可见文案必须走 `t('key')`，禁止在模板或 TS 中新增裸中文/英文硬编码（见 [i18n.md](./i18n.md)）。
- 订阅 Tauri 事件（`listen`）必须在组件销毁时注销（`onDestroy` 或 `$effect` 清理函数），避免重复监听。

### 目录与注释验收
- 运行 `npm run check`（`svelte-check` + `tsc`）与 `npm run build` 无警告、无错误。
- 新增页面或组件时，在文件顶部注明职责与外部事件/状态依赖。

---

## 3. 平台层 `unsafe` 附加要求（`crates/input`、`crates/dnd`）

- Workspace 级默认 `unsafe_code = "forbid"`，仅在 `crates/input` 与 `crates/dnd` 局部放开，并开启 `clippy::undocumented_unsafe_blocks = "deny"`。
- 每一处 `unsafe` 块必须写 `// SAFETY:`，明确说明指针有效性、线程归属（如 macOS 主线程 / 专用 RunLoop / Windows Hook 线程）与生命周期释放点。
