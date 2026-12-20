# 局域网键鼠共享（shareScreen）

Wails v2 + Svelte + TypeScript 桌面应用骨架。  
仅局域网；不含远程桌面与公网能力。界面默认简体中文，保留 i18n。

## 文档

- [文档中心](docs/README.md)
- [开发计划](docs/development-plan.md)
- [开发流程](docs/development-process.md)
- [总体设计](docs/design-lan-input-sharing.md)

## 环境

- Go 1.22+（推荐本机 Go 1.24，`GOTOOLCHAIN=local`）
- Node.js 18+
- Wails CLI v2：`go install github.com/wailsapp/wails/v2/cmd/wails@v2.11.0`

建议：

```bash
export GOTOOLCHAIN=local
export PATH="$(go env GOPATH)/bin:$PATH"
```

### 关于 `replace` 与 `.vscode`

当前 `go.mod` 使用：

```go
replace github.com/wailsapp/wails/v2 => ./third_party/wails-v2
```

原因：部分开发环境禁止创建路径中的 `.vscode` 目录，导致官方模块 zip 无法解压。首次克隆后请执行：

```bash
./scripts/bootstrap-wails-module.sh
```

在不受限的环境中，也可删除该 `replace` 行，直接使用模块代理。

macOS 链接若报 `UTType` 未定义，仓库已包含 `darwin_frameworks.go`（链接 `UniformTypeIdentifiers`）。

> 说明：未纳入官方模板中的 `.vscode` 配置。

## 常用命令

```bash
# 准备本地 wails 模块副本（若使用 replace）
./scripts/bootstrap-wails-module.sh

# 前端依赖
cd frontend && npm install && cd ..

# 单元测试
go test ./...

# 前端构建
cd frontend && npm run build && cd ..

# 生产构建（推荐脚本，不依赖 wails GetInfo）
./scripts/build.sh

# 或使用 Wails CLI（需本机 `wails doctor` 正常）
wails build
wails dev
```

## 平台优先级

1. macOS、Windows（首发）
2. Linux（后置，见开发计划 M7）
