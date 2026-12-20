# 局域网键鼠与跨机拖拽 — 设计文档

| 项 | 内容 |
|----|------|
| 状态 | Draft |
| 日期 | 2026-08-13 |
| 范围 | 局域网（LAN）多机键鼠共享、任意机热切换主控、跨机文件拖拽；桌面壳与控制面板 |
| 明确排除 | 远程桌面 / 屏幕推流；公网 / NAT 穿透 / 中继 |
| 平台策略 | **优先 macOS + Windows**；Linux 后置（见开发计划 M7） |
| 语言策略 | UI 默认 **简体中文**；保留 i18n（见 [i18n.md](./i18n.md)） |
| 协作与文档 | 中文交互；设计/优化/修 Bug 强制留存（见 [development-process.md](./development-process.md)） |

---

## 1. 目标与约束

### 1.1 产品目标

在同一局域网内，多台电脑（Windows / macOS / Linux）组成共享工作区，支持：

- **N 台设备**（非仅 2 台）：逻辑屏幕邻接图；网络为可信设备全互连（逻辑 mesh）
- **边缘穿越**：光标移出屏幕边界后进入邻接机器
- **键盘跟随焦点**：仅当前焦点机接收按键
- **任意机器热切换主控（Controller）**：任一已加入集群的机器均可接管「物理键鼠主控权」，无需重启会话
- **跨机文件拖拽**：在焦点机上拖起文件，光标穿越到另一台机器后放下，完成局域网传输落地
- **可配置布局**：可视化摆放各机相对位置
- **安全配对**：LAN 内强制加密与配对
- **中文界面**：用户可见文案默认简体中文，工程保留多语言能力

### 1.2 角色定义（重要）

将「主控」拆成两个正交概念，避免和「焦点」混淆：

| 角色 | 含义 | 数量 |
|------|------|------|
| **Controller（输入主控）** | 当前由其物理键鼠产生输入事件并向外转发的机器 | 全局 **恰好 1 个** |
| **Focus（输入焦点）** | 当前接收注入的机器（可以是 Controller 自己） | 全局 **恰好 1 个** |
| **Peer** | 已配对并在线的任意节点 | N 个 |
| **Layout Authority** | 布局编辑的写入权威（默认可由当前 Controller 持有，或固定为集群创建者） | 1 个逻辑权威 |

热切换主控 = **转移 Controller**，不是转移 Focus（Focus 可随光标继续留在原机，或按策略回到新 Controller 本机，见 §4.3）。

### 1.3 非目标（明确不做）

| 项 | 说明 |
|----|------|
| 远程桌面 / 屏幕推流 | 不传画面；键鼠与拖拽均不依赖看对方屏幕 |
| 公网 / NAT 穿透 / 中继服务器 | 仅 LAN；不做 STUN/TURN/云中继 |
| 完整网盘式文件同步产品 | 只做「拖拽触发的点对点传输」，不做常驻同步盘 |
| Linux 与 Mac/Win 同期 GA | Linux（含 X11）整体后置，不阻塞首发 |
| Wayland 完整对等支持 | 更后阶段实验 |

### 1.4 成功标准（MVP，以 macOS + Windows 为准）

1. ≥3 台 Peer 在线；边缘穿越与焦点切换稳定（含 Mac↔Win）
2. 任意 Peer 可通过约定手势/热键成为新 Controller，旧 Controller 释放捕获，会话不中断
3. 跨机拖拽：单文件与多文件、小文件与至少百 MB 级文件可完成；失败可提示（中文）
4. 同千兆局域网键鼠 P95 延迟 &lt; 20ms；拖拽走独立传输通道，不阻塞键鼠热路径
5. 界面默认简体中文，文案走 i18n
6. Linux 不作为本 MVP 退出条件

---

## 2. 总体架构

### 2.1 分层

```
┌──────────────────────────────────────────────────────────────┐
│  表现层：Wails v2 + Svelte                                    │
│  配对 / 设备列表 / 布局 / 权限引导 / 主控状态 / 传输进度       │
└────────────────────────────┬─────────────────────────────────┘
                             │ Wails Bindings
┌────────────────────────────▼─────────────────────────────────┐
│  业务层：Go                                                   │
│  发现 · 配对 · 集群成员 · Controller 选举/移交                 │
│  布局图 · Focus 状态机 · 拖拽会话编排                         │
└─────┬──────────────────┬──────────────────┬──────────────────┘
      │                  │                  │
┌─────▼──────┐   ┌───────▼───────┐   ┌──────▼──────────────┐
│ 网络层      │   │ 输入适配层     │   │ 拖拽 / 文件传输层    │
│ mDNS·TLS   │   │ capture/inject│   │ DnD 钩子 · 分片传输  │
│ 多路复用    │   │ keymap       │   │ 校验 · 断点（可选）   │
└────────────┘   └───────────────┘   └─────────────────────┘
```

### 2.2 进程与职责

| 组件 | 技术 | 职责 |
|------|------|------|
| 桌面壳 | **Wails v2** | 窗口、托盘、系统对话框、Go API |
| 控制面板 UI | **Svelte + TypeScript + Vite** | 配置、状态、进度（默认中文 + i18n）；不接触 OS 输入/拖拽内核 |
| 常驻核心 | **Go 1.22+** | 集群、Controller/Focus、事件转发、拖拽编排 |
| 平台输入 | **Go + CGO / `x/sys`** | 捕获与注入 |
| 平台拖拽 | **Go + 各 OS DnD API** | 识别拖出来源、在目标侧合成放置/接落盘 |

**原则：WebView 不参与全局输入与系统级拖拽；文件字节不走 UI 进程热路径。**

### 2.3 网络拓扑：逻辑 Mesh

- 所有已配对 Peer **两两可建 TLS 会话**（按需连接：至少保证「当前 Controller ↔ 其他 Peer」；推荐空闲时维持全员控制面连接以便快速热切换）
- **不再采用「永久单 Primary 星型」**作为终态模型
- 键鼠数据面：默认 **仅 Controller → 当前 Focus**（若 Focus≠Controller）；其他 Peer 不接收输入流
- 控制面：Controller 变更、布局、Focus、拖拽信令在相关节点间广播或点对点确认

```
  热切换前: Controller=A, Focus=C
       A ──input──► C
      / \           ^
     B   D          │ control plane mesh

  热切换后: Controller=B, Focus=C（策略可配置）
       B ──input──► C
      / \
     A   D
```

成员变更：上线加入；掉线摘除。若掉线的是 Focus → Focus 回落到当前 Controller 本机。若掉线的是 Controller → 触发 **自动选举**（见 §4.3）。

---

## 3. 技术选型总表

### 3.1 应用框架与语言

| 领域 | 选型 | 不选 / 备选 | 理由 |
|------|------|-------------|------|
| 桌面框架 | **Wails v2** | Electron；Tauri | Go 一体、体积小、三端打包 |
| UI | **Svelte + TS + Vite** | React/Vue | 设置与进度类 UI 足够；默认 zh-CN |
| i18n | 前端字典 + key（见 [i18n.md](./i18n.md)） | 硬编码散落文案 | 保留多语言能力，首期可不做切换入口 |
| 核心语言 | **Go** | — | 网络/并发；CGO 接系统 API |
| 模块路径 | `shareScreen`（可后续更名） | — | 与现有 `go.mod` 对齐 |

### 3.2 发现、传输与安全

| 领域 | 选型 | 说明 |
|------|------|------|
| 设备发现 | **mDNS / DNS-SD**（如 `grandcat/zeroconf`） | `_sharescreen._tcp.local.` |
| 备用发现 | UDP 广播 | mDNS 不可用时 |
| 控制面 / 键鼠数据面 | **TCP + TLS 1.3** | 有序、实现简单 |
| 大文件传输面 | **独立 TCP+TLS 流**（或同连接多路复用中的低优先级流） | **与键鼠通道隔离**，避免队头阻塞 |
| 后期可选 | QUIC | 仅当 TCP 实测不足再上 |
| 多路复用 | 推荐 **yamux / 自研 stream id** 于单 TLS 上分 `control` / `input` / `file` | 减少连接数，切换 Controller 更快 |
| 序列化 | 控制/输入：**长度前缀 + protobuf 或紧凑二进制**；文件：原始分片 + 元数据帧 | 输入热路径忌 JSON |
| 配对 | 配对码 / 确认 + 设备证书 | 信任持久化 |
| 加密 | TLS（设备证书） | LAN 强制 |
| 心跳 | 控制面 1–2s；三击失败离线 | 触发 Focus/Controller 回落或选举 |

### 3.3 平台输入技术选型

#### Windows

| 能力 | 选型 |
|------|------|
| 鼠标捕获 | **Raw Input** |
| 键盘捕获 | **`WH_KEYBOARD_LL`** |
| 注入 | **`SendInput`** |
| Go | **`golang.org/x/sys/windows`** + 薄封装 |
| MVP 不选 | 内核驱动 / Interception |

#### macOS

| 能力 | 选型 |
|------|------|
| 捕获 | **`CGEventTap`** |
| 注入 | **`CGEventPost`** |
| 权限 | 辅助功能 / 输入监控；`AXIsProcessTrusted` |
| Go | **CGO + CoreGraphics** |

#### Linux

| 显示协议 | 捕获 | 注入 | 态度 |
|----------|------|------|------|
| **X11** | **XInput2** | **XTest** | **后置（M7）** |
| **Wayland** | libei / EIS + 门户 | **uinput** | **更后** |

#### 库策略

自研 `internal/input/{windows,darwin,linux}`；`robotgo` 仅 POC。

### 3.4 跨机文件拖拽技术选型

拖拽分两段：**信令/体验（DnD）** 与 **字节传输（File Transfer）**。

#### 传输层（平台无关，Go）

| 项 | 选型 |
|----|------|
| 触发 | 源机检测到「文件拖拽中」且 Focus 因边缘穿越切到目标机 |
| 元数据 | 文件名、大小、MIME/扩展名、条数、目录相对路径（支持多文件/简单目录） |
| 传输 | 专用 `file` 流；分片（如 256KiB–1MiB）；SHA-256 整文件校验 |
| 落盘 | 目标机用户下载目录或上次目录；可配置「同名冲突：覆盖/重命名」 |
| 进度 | 控制面或 file 流进度帧 → UI |
| 取消 | 任一侧取消 → 删除未完成临时文件 |
| 明确不做（MVP） | 增量同步、秒传云端、跨 WAN |

#### Windows DnD

| 能力 | 选型 |
|------|------|
| 源（拖出感知） | OLE / Shell 拖拽相关钩子，或在拖拽期间轮询 `GetCursorPos` + 拖拽状态；优先 **IDropSource 链路可观测点** / 可访问的拖拽状态 API |
| 目标（落入） | 接收完成后用 Shell 通知或直接写文件系统；若需「真·放下到窗口」再评估 `IDropTarget` 模拟 |
| MVP 务实策略 | **跨边后改为「传输到目标机指定落盘目录 + 可选打开文件夹」**；「精确丢到某窗口客户区」为增强项 |

#### macOS DnD

| 能力 | 选型 |
|------|------|
| 源 | AppKit / `NSDraggingInfo` 相关监听（CGO 或小段原生 helper） |
| 目标 | 写落盘 + `NSWorkspace` 揭示文件；精确投入窗口为增强项 |
| 权限 | 可能涉及文件访问权限提示 |

#### Linux DnD

| 能力 | 选型 |
|------|------|
| X11 | **XDND** 协议感知 + 落盘 |
| Wayland | 后续；与输入同样受限 |

#### 产品语义（MVP 约定）

1. 用户在机器 A（Focus=A）拖起文件不松手  
2. 光标穿越到机器 B（Focus→B），拖拽会话绑定 `DragSession{files[], source=A, target=B}`  
3. 在 B 上松开：A→B 走 LAN 文件流；B 落盘并提示  
4. 若在回到 A 前取消/松开在无效区：取消会话  

> 说明：系统原生「拖到对面机器桌面图标上」的像素级 DnD 跨 OS 极难对齐；**MVP 保证跨机交付文件**，精确窗口投放作为 Phase 增强。

### 3.5 键码与事件模型

自有逻辑键码表；平台 adapter 双向映射。

| 类型 | 用途 |
|------|------|
| `MouseMoveRelative` / `Absolute` | 移动与切入校准 |
| `MouseButton` / `MouseWheel` | 鼠标 |
| `Key` | 键盘 |
| `FocusEnter` / `FocusLeave` | 焦点；Leave 释放修饰键 |
| `ControllerOffer` / `ControllerClaim` / `ControllerRelease` / `ControllerHandoff` | 主控热切换 |
| `DragBegin` / `DragTargetChanged` / `DragDrop` / `DragCancel` | 拖拽信令 |
| `FileOffer` / `FileChunk` / `FileAck` / `FileDone` / `FileAbort` | 文件传输 |

### 3.6 UI / 桌面壳

| 项 | 选型 |
|----|------|
| 托盘 | Wails 托盘；展示当前主控 / 焦点（中文） |
| 设置 | Svelte SPA，默认简体中文 |
| i18n | `frontend/src/locales/zh-CN.json` 等；用户文案禁止长期裸硬编码 |
| 布局编辑 | 画布拖拽；写回 Go |
| 热切换设置 | 热键、是否允许「本地键鼠活动抢占」 |
| 传输进度 | 托盘或面板进度条（中文状态文案） |
| 存储 | 信任设备、布局、落盘目录、热切换策略、locale（默认 zh-CN） |

---

## 4. Controller 热切换与 Focus 状态机

### 4.1 布局

- 邻接图持久化；与谁是 Controller 无关
- Layout Authority：默认集群创建者，或当前 Controller；变更经控制面同步

### 4.2 Focus 切换（边缘穿越）

```
光标越界 → 查邻居 → FocusLeave → FocusEnter + Absolute 校准 → 更新 active_focus_id
```

约束：

1. 全局唯一 Focus  
2. `FocusLeave` 必清修饰键  
3. Focus 节点掉线 → Focus = 当前 Controller  
4. 无邻居则夹紧光标  

### 4.3 Controller 热切换（目标能力）

#### 触发方式（均需支持，可配置开关）

| 触发 | 行为 |
|------|------|
| **热键声明** | 本机用户按「夺取主控」热键 → `ControllerClaim` |
| **本地物理输入抢占** | 非 Controller 机器上检测到本地键鼠活动 → 可选自动 Claim |
| **主动交出** | 当前 Controller 热键 `ControllerRelease` / 指定 `Handoff(target)` |
| **Controller 掉线** | 剩余节点按稳定规则选举（设备 ID 字典序或上次 Controller 偏好列表） |

#### 切换协议（简图）

```
Claimer                         Old Controller                 Peers
   |-- ControllerClaim(epoch+1) ----→                              |
   |←------- Challenge / OK --------|                              |
   |-- 开始本机 capture              |-- 停止转发 / 停 capture        |
   |         |←------ HandoffAck(epoch) -----广播给所有 Peer --------→|
   | 此后仅新 Controller 可发 input 流                              |
```

规则：

1. **epoch 单调递增**，防止双主脑  
2. 同时多个 Claim：epoch 大者胜；同 epoch 比 `device_id`  
3. 切换瞬间：旧 Controller `FocusLeave` 清理；可选策略：
   - **KeepFocus**（默认）：Focus 仍在原机，仅输入源改换  
   - **ReturnHome**：Focus 拉回新 Controller 本机  
4. 非 Controller 节点：**默认不启用全局捕获**（降低钩子冲突）；仅在成为 Controller 后启用 capture  
5. 所有 Peer 更新 `controller_id`；拒绝旧 epoch 的 input 包  

#### 与拖拽的交互

- 拖拽进行中一般 **禁止自动抢占**（避免传输中断）；允许显式热键（需确认取消拖拽）
- Controller 切换不取消已建立的 `file` 流（流在 source↔target 间，与谁是 Controller 无关）

---

## 5. 网络协议要点

### 5.1 服务发现

广播：实例名、协议版本、端口、设备 ID、能力位（`input` / `dnd` / `file`）、当前是否声明 Controller（仅信息，权威以 epoch 为准）。

### 5.2 连接生命周期

1. 发现 → TLS  
2. 配对信任  
3. 交换能力与分辨率  
4. 同步 `controller_id` + `epoch` + layout + focus  
5. 多路流就绪：`control` / `input` / `file`  
6. 心跳；掉线触发 §4.3 回落/选举  

### 5.3 包头原则

`magic | version | type | flags | stream | epoch | seq | payload_len`

- input 包必须带 **epoch**，过期丢弃  
- file 分片带 `transfer_id` + `offset`  

---

## 6. 安全设计

| 威胁 | 缓解 |
|------|------|
| 未授权控制 | 配对 + TLS；拒绝未知证书 |
| 双主脑抢控 | epoch + 确定性打破平局 |
| 未授权读文件 | 拖拽仅在用户手势下发起；目标侧可弹确认（可配置静默信任已配对设备） |
| 路径穿越 | 目标侧净化文件名；禁止 `..`；目录深度限制 |
| 误配对 | 短时配对窗 + UI 确认 |

**默认拒绝：未配对设备的注入与文件流。**

---

## 7. 仓库与模块结构（目标）

```
shareScreen/
├── main.go
├── app.go
├── frontend/                 # Svelte + Vite（locales/zh-CN.json）
├── internal/
│   ├── discovery/
│   ├── session/              # TLS、多路复用、配对、心跳
│   ├── cluster/              # 成员、epoch、Controller 选举/移交
│   ├── protocol/
│   ├── layout/
│   ├── focus/
│   ├── input/
│   │   ├── input.go
│   │   ├── keymap/
│   │   ├── windows/
│   │   ├── darwin/
│   │   └── linux/            # 后置
│   ├── dnd/
│   │   ├── windows/
│   │   ├── darwin/
│   │   └── linux/            # 后置
│   ├── transfer/
│   ├── config/
│   └── platform/
└── docs/                     # 设计、计划、流程、records 留存
```

构建标签示例：`//go:build windows` / `darwin` / `linux`（linux 实现可后补）。

分期、流程与文档门禁以以下文档为准（设计本文只保留摘要）：

- [development-plan.md](./development-plan.md)
- [development-process.md](./development-process.md)
- [i18n.md](./i18n.md)

---

## 8. 分阶段交付（摘要）

与开发计划里程碑对齐（**Mac + Win 优先**）：

| 阶段 | 内容 |
|------|------|
| M0 | Wails+Svelte 骨架、中文 UI、i18n 骨架、文档体系 |
| M1 | 发现、TLS、配对、多路复用 |
| M2 | 单平台键鼠 + Focus 垂直打通 |
| M3 | macOS ↔ Windows 键鼠互通 |
| M4 | Controller 热切换 |
| M5 | 跨机拖拽 MVP（落盘） |
| M6 | 硬化与预发（Mac/Win） |
| M7 | Linux X11 后置 |

### 明确不做（持续排除）

- 远程桌面 / 屏幕推流
- 公网中继与 NAT 穿透
- 网盘式同步产品

---

## 9. 测试策略

| 类型 | 内容 |
|------|------|
| 单测 | 布局、键码、Focus、**epoch 选举与冲突**、路径净化、分片重组 |
| 集成 | 三机穿越；A→B→C 连续热切换；切换中掉线；拖拽中切换拒绝/取消 |
| 传输 | 空文件、大文件、多文件、中断恢复（若做）、磁盘满 |
| 平台手工 | **以 macOS、Windows 为主**；权限、全屏应用、DnD 手感 |
| 性能 | 键鼠延迟；拖拽时键鼠是否仍流畅（通道隔离验证） |
| 文案 | 默认中文路径走查；缺 key 回退行为 |

自动化 CI：协议与纯 Go 逻辑；带 CGO 的输入层以 Mac/Win 矩阵或手工为主。

---

## 10. 风险与决策记录

| ID | 风险 | 决策 |
|----|------|------|
| R1 | Linux/Wayland 拖期 | **后置 M7**；不阻塞 Mac/Win 首发 |
| R2 | macOS 权限与公证 | CGEvent；发布清单单列；中文权限引导 |
| R3 | 双 Controller | 强制 epoch；非 Controller 默认不 capture |
| R4 | 拖拽精确跨窗口难 | MVP 落盘交付；精确投放增强 |
| R5 | 文件传输阻塞键鼠 | 独立 `file` 流 / 连接；输入优先调度 |
| R6 | 本地抢占误触 | 默认热键 Claim；本地抢占默认关、可开 |
| R7 | TCP 队头阻塞 | 键鼠与文件分流；不足再评 QUIC |
| R8 | 布局与 Controller 无关被误解 | 文档与中文 UI 明确两个角色 |
| R9 | 文案硬编码难国际化 | 强制 i18n key + zh-CN 字典 |

相关 ADR：[records/decisions/2026-08-13-平台优先级与中文界面.md](./records/decisions/2026-08-13-平台优先级与中文界面.md)

---

## 11. 决策摘要（给实现用）

1. **壳**：Wails v2 + Svelte + TypeScript；**UI 默认中文 + i18n**
2. **核心**：Go；输入、集群、拖拽编排、文件传输均在 Go
3. **范围**：仅 LAN；**不做**远程桌面与公网
4. **平台**：**macOS + Windows 优先**；Linux 后置
5. **拓扑**：可信 Peer **逻辑 mesh**；键鼠流仅 Controller→Focus
6. **主控**：支持 **任意机热切换 Controller**；**epoch** 防双主
7. **焦点**：全局唯一 Focus；与 Controller 正交
8. **发现**：mDNS（UDP 广播兜底）
9. **传输**：TCP+TLS；`control` / `input` / `file` 分流
10. **Windows 输入**：Raw Input + `WH_KEYBOARD_LL` + `SendInput`
11. **macOS 输入**：`CGEventTap` + `CGEventPost`
12. **Linux 输入**：后置；X11 XI2 + XTest
13. **跨机拖拽**：DnD 信令 + 分片传输；**MVP 落盘**
14. **安全**：配对信任 + TLS；文件名净化；拖拽中限制自动抢占
15. **文档**：设计/优化/Bug/决策/发布均按流程留存

---

## 12. 修订历史

| 版本 | 日期 | 说明 |
|------|------|------|
| 0.1 | 2026-08-13 | 初稿：单 Primary、键鼠选型 |
| 0.2 | 2026-08-13 | 纳入任意机热切换 Controller、跨机文件拖拽；排除远程桌面与公网；拓扑改为逻辑 mesh + epoch |
| 0.3 | 2026-08-13 | 对齐开发计划：Mac/Win 优先、中文 UI+i18n、强制文档留存；Linux 后置 |
