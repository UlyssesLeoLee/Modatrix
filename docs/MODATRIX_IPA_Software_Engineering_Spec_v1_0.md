# MODATRIX 软件工程规格书（IPA 分层设计版）

| 项目 | 内容 |
|---|---|
| 产品 | MODATRIX |
| 文档编号 | MODATRIX-SPEC-001 |
| 版本 | 1.0.1 |
| 日期 | 2026-12-10 |
| 文档状态 | 开发基线；非最终产品验收 |
| 运行语言 | Rust |
| 目标平台 | Windows 11、Linux；macOS 后续验证 |
| 适用范围 | 需求定义、基本设计、详细设计、接口设计、测试设计、运维与验收 |

> 本规格书是当前 Rust 开发分支的唯一工程状态说明。标记为「已实现」的功能必须有源代码和测试证据；标记为「进行中」或「未实现」的功能不得在发布说明中描述为已完成。

---

## 1. 产品概述

### 1.1 产品目标

MODATRIX 是面向 3D 资产与动画制作的 AI 视觉审查、反馈和修改工作站。目标工作流：

**Review → Understand → Plan → Preview → Approve → Commit → Verify**

产品将逐步整合：

1. 2D 参考图像与 3D 模型的多视角校准。
2. 轮廓、关键点、深度、法线及语义区域差异分析。
3. 通过 MCP 将实际参考图、模型渲染图和差异图交给 ChatGPT 对话。
4. 将自然语言反馈转换为结构化编辑提案。
5. 对 Mesh、骨骼、蒙皮权重和 Motion 执行非破坏性修改。
6. 人工审批、版本提交、回归测试和可追溯证据。

### 1.2 纯 Rust 原则

应用运行时只使用 Rust：

- 不使用 Python 运行时。
- 不使用 Node.js 运行时。
- 不链接 OpenCV C++ 库。
- 不依赖 Blender 可执行程序或 Blender Python API。
- AI 工作流采用 Rust 原生 DAG，不依赖 Python LangGraph。
- OpenCV 类视觉能力由 Rust 图像处理和几何算法实现；不得将其描述为使用了 OpenCV C++。

允许使用 Rust crate、系统图形驱动、操作系统文件系统和受控 HTTPS 服务。

### 1.3 当前版本边界

当前分支已建立 Rust Domain、HTTP API、Rust Agent DAG、两阶段审批与 Bevy 桌面壳。当前仍不是完整 DCC 产品。真实 GLB 往返、多视角校准、MCP 图片连接、持久化存储和完整 3D 编辑器仍须完成并通过验收。

---

## 2. 需求定义

### 2.1 功能需求

| ID | 需求 | 优先级 | 当前状态 | 验收条件 |
|---|---|---:|---|---|
| FR-001 | 资产域模型包含 Mesh、Vertex、Skeleton、Joint、AnimationClip、Track 和 Keyframe | P0 | 已实现 | 单元测试验证合法数据与非法数据 |
| FR-002 | 验证骨骼父子关系、权重、四元数、动画时间轴 | P0 | 已实现 | 循环骨骼、非法索引、非有限值和权重异常均被拒绝 |
| FR-003 | 编辑操作在候选副本中执行，不直接修改源资产 | P0 | 已实现 | 失败操作不改变源对象 |
| FR-004 | 通过 API 创建变更预览 | P0 | 已实现 | 版本匹配、操作合法且候选哈希生成 |
| FR-005 | 提交前必须由独立 Reviewer 凭证建立审批记录 | P0 | 已实现 | 无审批、错误审批、错误候选哈希均不能提交 |
| FR-006 | Commit 绑定资产、变更集、基础版本、候选 SHA-256、审批人和幂等键 | P0 | 已实现 | 任一绑定字段不匹配均拒绝 |
| FR-007 | AI Planner 从资产与反馈生成 EditOperation | P1 | 已实现基础流程 | LLM 返回内容必须解析并通过 Domain 校验 |
| FR-008 | Agent 工作流使用 Rust DAG 管理 Fetch、Plan、Preview | P1 | 已实现 | DAG 拓扑排序和环检测测试通过 |
| FR-009 | API 与 Agent 之间使用 Bearer Token | P0 | 已实现 | 缺失、空值和错误 Token 均拒绝 |
| FR-010 | API 和 Reviewer 使用不同凭证 | P0 | 已实现 | 服务启动时拒绝相同凭证 |
| FR-011 | 资产与变更历史持久化 | P0 | 已实现基础 JSON 原子快照 | 服务重启后资产、历史、预览、审批和提交记录可恢复 |
| FR-012 | GLB/GLTF 导入、编辑和无损导出 | P0 | 已实现静态场景导入；编辑与无损导出未实现 | 读写往返后 Mesh、材质、UV、Skin、Morph、Animation 清单一致 |
| FR-013 | 多视角相机标定和 2D/3D 投影校准 | P0 | 已实现单视角外参细化；多视角未实现 | 正反侧及斜视图的标定、误差和置信度报告通过 |
| FR-014 | 图像轮廓、边缘、关键点、深度和法线差异分析 | P0 | 已实现轮廓 IoU、Chamfer 和差异图；关键点/深度/法线未实现 | 固定相机下产生可复现的区域指标与差异图 |
| FR-015 | MCP 将参考图、实际渲染图和差异图传入 ChatGPT | P0 | 已实现 MCP stdio/HTTP 图像块；ChatGPT 账号联调待验收 | ChatGPT 工具调用返回三个独立 PNG 图像块 |
| FR-016 | MCP 将 ChatGPT 反馈写入版本化 Review 数据 | P0 | 已实现 bundle 绑定的结构化反馈文件；API 版本库集成未实现 | 反馈绑定 review_id、asset_hash、region 和 severity |
| FR-017 | Bevy 桌面端加载真实 GLB 并提供相机、时间轴、选区与批注 | P1 | 原型 | 实际资产导入、选区和相机状态回归通过 |
| FR-018 | GitHub Actions 执行格式、Lint、单元、集成和 E2E 测试 | P0 | 已配置 | CI 所有步骤通过并保留日志及测试产物 |

### 2.2 非功能需求

| ID | 质量属性 | 要求 |
|---|---|---|
| NFR-001 | 安全 | 不得存在默认弱 Token；API 与 Reviewer 凭证分离 |
| NFR-002 | 数据完整性 | 变更采用候选副本、SHA-256 和版本比较 |
| NFR-003 | 可恢复性 | 失败预览不得破坏源资产；持久化完成后需支持崩溃恢复 |
| NFR-004 | 可追溯性 | 每次反馈、提案、审批、提交均关联唯一 ID 与哈希 |
| NFR-005 | 可测试性 | 关键逻辑提供纯函数测试；端到端测试覆盖真实 HTTP 往返 |
| NFR-006 | 可移植性 | 核心逻辑不依赖特定 DCC 软件 |
| NFR-007 | 真实性 | 静态测试不得冒充动态、物理或动画验收 |
| NFR-008 | 可扩展性 | Domain、Vision、Agent、MCP、Desktop 分层解耦 |

---

## 3. 基本设计

### 3.1 系统组件

```mermaid
flowchart TD
    UI[Bevy Desktop Shell]
    API[Rust API / Axum]
    DOMAIN[ff3d-domain]
    AGENT[ff3d-agent / Rust DAG]
    VISION[Vision & Calibration Engine]
    MCP[MCP Connector]
    STORE[Persistent Asset & Evidence Store]
    CHAT[ChatGPT Conversation]

    UI --> API
    API --> DOMAIN
    AGENT --> API
    VISION --> STORE
    VISION --> MCP
    MCP <--> CHAT
    CHAT --> MCP
    MCP --> AGENT
    API --> STORE
    DOMAIN --> API
```

当前实际实现：Domain、API、Agent、JSON 快照持久化、单视角静态 GLB Vision、MCP stdio/HTTP 图像反馈、Bevy shell。多视角、动态模型评估、完整 GLB 往返和 ChatGPT 账号联调仍未通过验收。

### 3.2 Crate 划分

| Crate | 职责 | 禁止承担的职责 |
|---|---|---|
| ff3d-domain | 资产数据结构、约束验证、编辑操作 | HTTP、文件上传、LLM 请求 |
| ff3d-api | 身份验证、资产服务、预览、审批、提交 | 直接信任 AI 的编辑结果 |
| ff3d-agent | DAG、提示构造、LLM 解析、操作预检 | 持有 Reviewer Token 或绕过审批 |
| ff3d-vision（计划） | GLB 读取、相机标定、投影、图像度量 | 修改源资产或自行宣布验收 |
| ff3d-mcp（计划） | 图像和 Review 数据的 MCP 工具接口 | 直接执行未审批的几何写操作 |
| desktop-shell | Bevy 视口与交互 | 复制 Domain 业务规则 |

### 3.3 资产域模型

- AssetDocument：资产标识、名称、版本、Mesh、Skeleton、Animation。
- Mesh：唯一 ID、名称、Vertex 集合。
- Vertex：位置、关节索引、权重。
- Skeleton：Joint 集合。
- Joint：父关节、Rest Translation、Rest Rotation。
- AnimationClip：时长与 AnimationTrack。
- AnimationTrack：关节、通道、Keyframe 集合。
- EditOperation：顶点位置、Skin Weight、Keyframe Upsert、Keyframe Shift。

当前 Domain 的 Skin Weight 表示最多四个影响关节。GLB 全影响数保真仍未实现，不能将此数据结构描述为完整 glTF Skinning 往返能力。

### 3.4 变更状态机

```mermaid
stateDiagram-v2
    [*] --> Draft
    Draft --> PreviewReady: Domain 校验成功
    Draft --> Rejected: Domain 校验失败
    PreviewReady --> Approved: Reviewer Token + 审批记录
    PreviewReady --> Stale: 基础版本变化
    Approved --> Committed: 精确候选哈希匹配
    Approved --> Stale: 基础版本变化
    Committed --> [*]
    Rejected --> [*]
    Stale --> [*]
```

Agent 只负责生成 Draft 和 Preview。Reviewer 凭证不进入 LLM 请求、提示词、Agent 环境变量或普通 API 响应。

---

## 4. 详细设计

### 4.1 Domain 编辑事务

1. 读取当前 AssetDocument。
2. 校验 base_version。
3. Clone 当前资产生成 candidate。
4. 顺序应用 EditOperation。
5. 验证完整 candidate。
6. 成功则返回 candidate；失败则丢弃 candidate。
7. 不在 Domain 层修改源对象。

### 4.2 Skeleton 验证

- parent_index 必须位于关节集合范围。
- 不允许关节引用自身。
- 沿每个 Joint 的祖先链检测循环。
- Rest Rotation 必须是有限且近似单位长度的四元数。

### 4.3 Skin Weight 验证

- 每个权重必须有限且非负。
- 关节索引必须存在。
- 同一 Vertex 的输入影响列表不允许重复 Joint。
- 归一化累加使用 f64，避免多个大 f32 权重相加溢出。
- 非零权重和必须归一化至 1 附近的容差范围。

### 4.4 API 接口

| Method | Path | 说明 |
|---|---|---|
| GET | /api/v1/health | 服务健康状态 |
| POST | /api/v1/assets | 创建资产 |
| GET | /api/v1/assets/{asset_id} | 获取资产 |
| GET | /api/v1/assets/{asset_id}/history | 获取历史 |
| POST | /api/v1/assets/{asset_id}/reviews | 保存 Review Frame |
| POST | /api/v1/assets/{asset_id}/changesets/preview | 生成候选 |
| POST | /api/v1/assets/{asset_id}/changesets/{changeset_id}/approve | Reviewer 审批 |
| POST | /api/v1/assets/{asset_id}/changesets/{changeset_id}/commit | 提交精确候选 |

### 4.5 Preview 与 Approval 数据绑定

Preview 必须返回：

- changeset_id
- asset_id
- base_version
- operation_count
- idempotency_key
- candidate_sha256
- candidate

Approval 绑定：

- approval_id
- changeset_id
- asset_id
- base_version
- candidate_sha256
- approved_by
- note

Commit 前逐项验证绑定。任何字段不匹配、候选内容变化或资产版本变化均返回冲突，不执行提交。

### 4.6 Agent DAG

```mermaid
flowchart LR
    A[Load Asset] --> B[Plan Operations]
    B --> C[Domain Preflight]
    C --> D[Create Preview]
    D --> E[Human Approval]
    E --> F[Commit Approved Candidate]
```

当前 Agent CLI 实现 Load Asset、Plan、Domain Preflight 和 Preview；Approval 与 Commit 通过单独命令执行。AI Planner 可使用 OpenAI-compatible Chat Completions 接口，也可从 JSON 文件读取已审核操作。

### 4.7 认证策略

- FF3D_API_TOKEN：普通 API 身份。
- FF3D_REVIEWER_TOKEN：审批身份。
- 两者长度至少 32 字符且不得相同。
- 不允许空 Token 放行。
- Reviewer Token 仅在审批请求中通过独立 Header 传入。
- Agent Planner 不读取 Reviewer Token。
- 生产部署需使用 Secret Manager、TLS 和访问审计。

### 4.8 Vision 与 MCP 后续接口契约

计划中的 Review Bundle 至少包含：

- review_id、asset_id、source_sha256。
- camera_id、intrinsics、extrinsics。
- reference.png、actual_render.png、difference_overlay.png。
- silhouette IoU、landmark error、contour distance。
- valid_point_count、visibility、confidence、uncertainty。
- static/dynamic 标记和 limitations。

MCP 的 get_latest_review_bundle 应返回 Manifest 及三个独立 PNG Image Content Block。submit_feedback 仅保存反馈，不应直接执行模型修改。ChatGPT 通过连接的 MCP 工具调用获取图像；MCP 不应声称可以主动向任意既有聊天窗口推送消息。

---

## 5. 测试设计

### 5.1 单元测试

| ID | 测试目标 | 预期 |
|---|---|---|
| UT-DOM-001 | 合法资产验证 | PASS |
| UT-DOM-002 | 骨骼父索引越界 | REJECT |
| UT-DOM-003 | 多关节父链循环 | REJECT |
| UT-DOM-004 | Skin Weight 非法索引 | REJECT |
| UT-DOM-005 | 超大有限权重归一化 | 无 f32 累加溢出 |
| UT-DOM-006 | 非有限位置或四元数 | REJECT |
| UT-DOM-007 | Keyframe 时间超过 Clip | REJECT |
| UT-API-001 | API Token 精确比较 | 正确接受/拒绝 |
| UT-API-002 | 空 Token | REJECT |
| UT-API-003 | Reviewer 与候选哈希绑定 | 精确匹配才通过 |
| UT-API-004 | 错误 Reviewer | REJECT |
| UT-API-005 | 修改候选后复用审批 | REJECT |
| UT-AGT-001 | DAG 正常拓扑排序 | PASS |
| UT-AGT-002 | DAG 存在环 | REJECT |

### 5.2 端到端测试

脚本：`scripts/e2e-api-agent-approval.sh`

执行顺序：

1. 生成随机 API Token 和 Reviewer Token。
2. 启动真实 ff3d-api 二进制。
3. 通过 HTTP 创建 demo_asset。
4. 调用 ff3d-agent 生成 Preview。
5. 记录 changeset_id、candidate_sha256 和 idempotency_key。
6. 使用不存在的 approval_id 尝试 Commit，必须失败。
7. 使用独立 Reviewer Token 执行 Approval。
8. 比较 Approval 与 Preview 的 candidate_sha256。
9. 使用 approval_id 执行 Commit。
10. 再次 GET 资产，确认 version=2 且指定顶点权重为 0.25/0.75。

E2E 必须启动实际 API 进程并通过 HTTP 完成，不得仅调用内部函数模拟 API。

### 5.3 CI 验收

GitHub Actions 必须依次通过：

1. Rust stable toolchain。
2. Cargo lockfile 生成。
3. rustfmt。
4. Clippy（warnings as errors）。
5. Workspace unit/integration tests。
6. Workspace build。
7. API-Agent approval E2E。
8. 上传 E2E 日志或测试产物。

CI 通过是代码质量门槛，不等同于艺术质量、GLB 保真或完整产品验收。

---

## 6. 数据、日志与运维

### 6.1 数据持久化要求

当前 API 已使用原子 JSON 快照实现基础持久化；正式发布前仍需增加跨进程锁、快照轮转、备份恢复、并发写入和损坏恢复测试。当前快照覆盖：

- AssetDocument 与版本历史。
- PendingChangeSet 与候选哈希。
- ApprovalReceipt 与审计记录。
- CommitReceipt 与幂等键。
- ReviewFrame、图片文件及反馈记录。

文件或数据库更新必须使用事务或原子替换策略，并测试异常退出恢复。

### 6.2 审计日志

至少记录：

- request_id、actor_id、asset_id。
- source_version、candidate_version。
- changeset_id、approval_id、commit_id。
- source_sha256、candidate_sha256。
- 失败原因与时间戳。

不得记录 Token、密钥或未授权的私人模型内容。

---

## 7. 发布验收门槛

### 7.1 工程发布门槛

- [ ] Workspace 全部 crate 编译通过。
- [ ] Clippy 无警告。
- [ ] 单元和集成测试通过。
- [ ] API-Agent E2E 通过。
- [ ] 持久化与崩溃恢复通过。
- [ ] 所有写操作均具备版本和哈希约束。
- [ ] 安全审查无审批绕过和凭证泄漏。

### 7.2 3D 产品发布门槛

- [ ] 实际 GLB/GLTF 导入和导出。
- [ ] Mesh、材质、UV、纹理、Skin、Morph、Animation 往返保真。
- [ ] 多视角相机标定与 2D/3D 对照。
- [ ] 实际模型的深度缓冲渲染和差异图。
- [ ] MCP Remote HTTP 与 Stdio 双模式。
- [ ] ChatGPT 实际会话收到三张反馈图片。
- [ ] ChatGPT 反馈进入 Review 数据并可追溯。
- [ ] Bevy 桌面端实际加载模型、定位区域并显示差异。
- [ ] 独立 GLB Viewer 验证导出结果。
- [ ] Windows 11 和 Linux E2E 验收。

### 7.3 禁止的验收替代

- 静态截图不得替代动态动画测试。
- 单个测试三角形不得替代真实角色模型。
- JSON 结构可读不得替代 GLB Viewer 实际渲染。
- MCP 工具注册成功不得替代 ChatGPT 真实会话图像回传。
- API Preview 成功不得替代 Reviewer 审批和 Commit。
- 文件大小、顶点数量或版本号增加不得单独作为质量提升证据。

---

## 8. 当前状态与下一阶段

当前已推进：

- Python LangGraph 服务移除，改为 Rust 原生 DAG Agent。
- Domain 增加骨骼父链循环检测。
- Skin Weight 归一化改为 f64 累加。
- API 默认弱 Token 移除，改为 fail-closed。
- API 与 Reviewer 使用不同凭证。
- Preview 候选 SHA-256 与 Approval 绑定。
- Commit 必须引用服务端审批记录。
- 添加 Agent DAG 单元测试、审批绑定测试和真实 HTTP E2E 脚本。

当前阻塞：

1. API 当前为原子 JSON 快照，仍需强化并发写入、备份和灾难恢复。
2. Vision 已能静态导入 GLB 并生成单视角轮廓差异；动态 Skin/Morph/Animation 和多视角校准未完成。
3. MCP 已提供 Stdio/Streamable HTTP 图像块与反馈存储；ChatGPT 账号级真实联调未完成。
4. MCP 反馈尚未自动进入 API 的持久化 Review 版本库。
5. Bevy 桌面端尚未达到真实模型审查工作站的完成度。

后续必须按「数据与安全 → GLB 往返 → Vision 校准 → MCP 图像反馈 → 桌面交互 → 全链路验收」推进。任何阶段未通过，都应保留真实状态，不得将未实现功能标记为完成。
