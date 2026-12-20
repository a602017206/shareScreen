# 开发流程与文档留存规范

| 项 | 内容 |
|----|------|
| 状态 | Active |
| 日期 | 2026-08-13 |
| 适用范围 | 本仓库全部设计、开发、优化、缺陷修复、发布 |

---

## 1. 全局原则

1. **中文交互**：团队沟通、Issue/PR 描述、用户可见文案、过程文档默认使用简体中文。  
2. **界面中文优先**：产品 UI 默认 `zh-CN`；技术上保留 i18n，便于日后加语言（见 [i18n.md](./i18n.md)）。  
3. **平台优先**：功能以 **macOS、Windows** 为验收主力；Linux 相关工作默认排入后置里程碑，不得静默占用 P0。  
4. **文档留存强制**：凡设计、方案变更、优化、Bug 修复、重要决策，**必须**在 `docs/records/` 留下记录后，方可视为完成。  
5. **设计落地**：实现须可追溯到 [design-lan-input-sharing.md](./design-lan-input-sharing.md) 或专项设计记录；若实现偏离设计，先改文档再合代码（或同 PR 内同时改）。

---

## 2. 工作流总览

```
需求/问题
   │
   ▼
是否改行为/架构？ ──是──► 写设计/ADR（records/design 或 decisions）
   │                         │
   否                        ▼
   │                    评审（可异步）
   ▼                         │
实现（含测试）◄────────────────┘
   │
   ▼
优化或修 Bug？──是──► 写 optimize / bugs 记录
   │
   ▼
更新主文档（如影响计划/设计/i18n）
   │
   ▼
PR（中文说明 + 文档链接）→ 合并 → 必要时写 releases
```

---

## 3. 文档留存制度（强制）

### 3.1 何时必须写文档

| 活动 | 必须产出 | 目录 |
|------|----------|------|
| 新功能 / 专项设计 | 设计说明 | `docs/records/design/` |
| 架构或产品取舍 | ADR 决策 | `docs/records/decisions/` |
| 性能/体验优化 | 优化记录 | `docs/records/optimize/` |
| Bug 修复 | 缺陷记录 | `docs/records/bugs/` |
| 版本发布 | 发布说明 | `docs/records/releases/` |
| 里程碑开始/结束 | 更新开发计划进度 + 简短总结可放 design 或 releases | `docs/development-plan.md` 等 |

**例外（可只写 PR 说明、不建独立文件）**：纯文案错别字、注释修正、不影响行为的格式化。若评审方要求补记录，仍需补。

### 3.2 命名规范

```
YYYY-MM-DD-简短中文或英文标题.md

示例：
2026-08-13-controller-epoch-冲突处理.md
2026-08-20-macos-辅助功能权限引导.md
2026-09-01-修复-焦点切换修饰键卡住.md
```

### 3.3 模板位置

| 类型 | 模板 |
|------|------|
| 设计 | [records/_templates/design.md](./records/_templates/design.md) |
| 优化 | [records/_templates/optimize.md](./records/_templates/optimize.md) |
| Bug | [records/_templates/bug.md](./records/_templates/bug.md) |
| 决策 ADR | [records/_templates/decision.md](./records/_templates/decision.md) |
| 发布 | [records/_templates/release.md](./records/_templates/release.md) |

复制模板到对应目录后填写，保留模板文件勿改成业务内容。

### 3.4 与主文档的关系

- **主设计 / 开发计划 / 流程 / i18n**：稳定共识，改动需追加「修订历史」。  
- **records/**：过程证据与专项细节，主文档只保留结论摘要并链接到 record。  
- 禁止只改代码不改文档导致「口口相传」。

### 3.5 完成定义（DoD）含文档

任一任务完成须满足：

1. 代码与测试达到本任务退出标准  
2. 所需 record 已创建且路径写入 PR 描述  
3. 若影响用户文案：中文定稿，并走 i18n key（不得硬编码散落无法抽取的字符串——见 i18n 规范）  
4. 若影响平台范围：注明是否包含 Linux；默认不含  

---

## 4. 分支与提交建议

| 项 | 约定 |
|----|------|
| 主分支 | `main`（稳定） |
| 开发分支 | `develop` 或功能分支 `feature/<中文或英文简述>` |
| 修复分支 | `fix/<简述>` |
| 提交说明 | 推荐中文；格式如 `修复：焦点切换时 Ctrl 卡住`、`文档：补充热切换设计` |
| PR 描述 | 中文；必填「改动说明 / 测试方式 / 文档链接」 |

不强制特定 Git Flow；但 **合入前文档门禁不可跳过**。

---

## 5. 评审清单（PR）

- [ ] 行为是否与设计/record 一致  
- [ ] macOS / Windows 影响面是否说明；Linux 是否误改且无计划  
- [ ] 用户可见字符串是否走 i18n，默认中文是否正确  
- [ ] 是否新增/更新 `docs/records/**`  
- [ ] 是否需要更新 `development-plan.md` 里程碑勾选  
- [ ] 键鼠/文件通道是否误阻塞（若相关）  
- [ ] 安全：配对、路径净化、epoch（若相关）  

---

## 6. 缺陷处理流程

1. **复现**（平台、版本、拓扑：几台、谁是 Controller/Focus）  
2. **建记录** `records/bugs/YYYY-MM-DD-标题.md`（可先写现象，修完补根因）  
3. **修复 + 回归**  
4. **记录根因、方案、是否回归测试、是否遗留**  
5. 若暴露设计缺陷 → 另开 `records/design/` 或 ADR，并改主设计修订史  

---

## 7. 优化处理流程

1. 先写优化动机与基线指标（无基线则先测量）  
2. `records/optimize/` 记录方案与对比数据  
3. 实现后更新数字；无提升则记录「尝试失败」同样留存  

---

## 8. 发布流程

1. 更新版本号与 `records/releases/vX.Y.Z.md`（中文）  
2. 列出：新功能、修复、已知问题、平台支持矩阵（Mac/Win/Linux）  
3. 安装/权限步骤用中文写清  
4. 标签与构建产物归档  

---

## 9. 日常节奏建议

| 节奏 | 动作 |
|------|------|
| 每日 | 短同步（中文）；阻塞记入 bugs/decisions |
| 每里程碑初 | 核对 [development-plan.md](./development-plan.md) 任务拆分 |
| 每里程碑末 | 演示 + 补 releases 或里程碑总结 record |
| 设计变更 | 先文档后代码（紧急热修可先修后补同一工作日内文档） |

**紧急热修例外**：允许先合修复，但 **同一工作日内** 必须补齐 `records/bugs/`，否则视为流程违约。

---

## 10. 目录一览

```
docs/
├── README.md
├── design-lan-input-sharing.md
├── development-plan.md
├── development-process.md    ← 本文
├── i18n.md
└── records/
    ├── _templates/
    ├── design/
    ├── optimize/
    ├── bugs/
    ├── decisions/
    └── releases/
```

---

## 11. 修订历史

| 版本 | 日期 | 说明 |
|------|------|------|
| 0.1 | 2026-08-13 | 初稿：中文、i18n、平台优先级、强制文档留存与 DoD |
